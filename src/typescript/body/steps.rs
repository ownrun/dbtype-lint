//! Read the statements of a function as steps.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::Values;
use crate::code::children;
use crate::report::Unreadable;
use crate::typescript::body::{Body, Known, Returns, STEP, arguments, find};
use crate::typescript::part;
use crate::values::checks::{Step, Test};

impl<'a> Body<'a> {
    /// The steps of a function with one parameter.
    pub fn steps(&mut self, node: Node<'_>, returns: &Returns) -> Result<Vec<Step>, Unreadable> {
        if node.has_error() {
            return Err(self.refuse(node, "cannot read this function"));
        }
        let input = match part(node, "parameter") {
            // `value => …`
            Some(only) => Some((only, None)),
            None => {
                let inputs = part(node, "parameters").map(children).unwrap_or_default();
                match inputs[..] {
                    [only] => part(only, "pattern").map(|name| (name, part(only, "type"))),
                    _ => None,
                }
            }
        };
        let Some((name, ty)) = input.filter(|(name, _)| name.kind() == "identifier") else {
            return Err(self.refuse(node, "this function does not take one value"));
        };
        let ty = ty.map_or("", |ty| self.file.text(ty).trim_start_matches(':').trim());
        let is_known = match ty {
            "" | "unknown" | "any" => true,
            "string" => matches!(self.base, Values::Text(_)),
            "number" => matches!(self.base, Values::Number(_)),
            other => other == self.ty,
        };
        if !is_known {
            return Err(self.refuse(name, "this function takes something else"));
        }
        self.names.insert(self.file.text(name).to_owned());
        let Some(body) = part(node, "body") else {
            return Err(self.refuse(node, "cannot read this function"));
        };
        if body.kind() == "statement_block" {
            return self.block(body, returns);
        }
        let mut steps = Vec::new();
        self.answer(body, returns, &mut steps)?;
        Ok(steps)
    }

    /// Whether the function takes one text or number, as the type holds it.
    pub fn takes_base(&self, node: Node<'_>) -> bool {
        let inputs = part(node, "parameters").map(children).unwrap_or_default();
        let [input] = inputs[..] else {
            return false;
        };
        let ty = part(input, "type").map_or("", |ty| self.file.text(ty));
        ["string", "number", "unknown"].contains(&ty.trim_start_matches(':').trim())
    }

    fn block<'n>(&mut self, node: Node<'n>, returns: &Returns) -> Result<Vec<Step>, Unreadable> {
        let mut steps = Vec::new();
        let inside = |node: Node<'n>| match node.kind() {
            "statement_block" => children(node),
            _ => vec![node],
        };
        let statements = match node.kind() {
            "else_clause" => children(node).into_iter().flat_map(inside).collect(),
            _ => inside(node),
        };
        for statement in statements {
            self.statement(statement, returns, &mut steps)?;
        }
        Ok(steps)
    }

    fn statement(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        match node.kind() {
            "return_statement" => match (children(node).first(), returns) {
                (Some(value), _) => self.answer(*value, returns, steps),
                (None, Returns::Asserts(_)) => {
                    steps.push(Step::Accept(Test::Always));
                    Ok(())
                }
                (None, _) => {
                    steps.push(Step::Accept(Test::Never));
                    Ok(())
                }
            },
            "throw_statement" => {
                steps.push(Step::Accept(Test::Never));
                Ok(())
            }
            "if_statement" => {
                let test = part(node, "condition").map_or(Test::Always, |test| self.test(test));
                let branch = |name: &str| match part(node, name) {
                    Some(branch) => self.inner().block(branch, returns),
                    None => Ok(Vec::new()),
                };
                steps.push(Step::If(
                    test,
                    branch("consequence")?,
                    branch("alternative")?,
                ));
                Ok(())
            }
            "switch_statement" => self.switch(node, returns, steps),
            "lexical_declaration" => {
                for one in children(node) {
                    if let Some((name, value)) = part(one, "name").zip(part(one, "value")) {
                        self.assign((one, name, value), false, steps)?;
                    }
                }
                Ok(())
            }
            "expression_statement" => {
                let Some(inner) = children(node).first().copied() else {
                    return Ok(());
                };
                let sides = part(inner, "left").zip(part(inner, "right"));
                match (inner.kind(), sides) {
                    ("assignment_expression", Some((left, right))) => {
                        self.assign((inner, left, right), true, steps)
                    }
                    // `assertSlug(value)`
                    ("call_expression", _) if self.takes_value(inner) => {
                        let test = self.asserted(inner);
                        steps.push(Step::Must(test.unwrap_or_else(|| self.unread(inner))));
                        Ok(())
                    }
                    _ => self.harmless(node, returns, steps),
                }
            }
            _ => self.harmless(node, returns, steps),
        }
    }

    /// A step that the linter cannot read. It must not accept the value or change it.
    fn harmless(
        &self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let mut open = vec![node];
        let mut calls = false;
        while let Some(node) = open.pop() {
            let left = part(node, "left").or_else(|| part(node, "argument"));
            let kinds = [
                "assignment_expression",
                "augmented_assignment_expression",
                "update_expression",
            ];
            let changes = kinds.contains(&node.kind())
                && left.is_some_and(|left| {
                    let name = self.file.text(left);
                    self.names.contains(name) || self.known.contains_key(name)
                });
            let mut answer = Vec::new();
            if node.kind() == "return_statement" {
                self.inner().statement(node, returns, &mut answer)?;
                calls = true;
            }
            let refuses = matches!(answer[..], [] | [Step::Accept(Test::Never)]);
            // Code after `try` can go on after an error.
            if changes || !refuses || node.kind() == "try_statement" {
                return Err(self.refuse(node, STEP));
            }
            calls |= node.kind() == "throw_statement";
            calls |= node.kind() == "call_expression" && self.takes_value(node);
            open.extend(children(node));
        }
        if calls {
            steps.push(Step::Must(Test::Unread(self.refuse(node, STEP))));
        }
        Ok(())
    }

    fn assign(
        &mut self,
        (node, name, value): (Node<'_>, Node<'_>, Node<'_>),
        is_later: bool,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let name = self.file.text(name).to_owned();
        let is_field = name.starts_with("this.");
        let is_known = self.names.contains(&name)
            || (is_later && self.is_branch && self.known.contains_key(&name));
        self.known.remove(&name);
        if self.is_value(value) {
            self.names.insert(name);
            return Ok(());
        }
        if let Some(rule) = self.clean(value) {
            self.names = BTreeSet::from([name]);
            self.known.clear();
            steps.push(Step::Clean(rule, self.file.place(value)));
            return Ok(());
        }
        // `const value = slugSchema.parse(input)`
        if let Some(parsed) = self.parsed(value) {
            self.names = BTreeSet::from([name]);
            self.known.clear();
            steps.extend(parsed?);
            return Ok(());
        }
        if is_known || is_field {
            return Err(self.refuse(node, STEP));
        }
        let known = match self.measure(value) {
            Some(measure) => Some(Known::Measure(measure)),
            None => match self.test(value) {
                Test::Unread(_) => None,
                test => Some(Known::Test(test)),
            },
        };
        if let Some(known) = known {
            self.known.insert(name, known);
        }
        Ok(())
    }

    fn answer(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        if !matches!(returns, Returns::Made(_)) {
            steps.push(Step::Accept(self.test(node)));
            return Ok(());
        }
        let made = self.plain(node);
        if made.kind() == "ternary_expression" {
            let branch = |name: &str| {
                let mut steps = Vec::new();
                if let Some(node) = part(made, name) {
                    self.inner().answer(node, returns, &mut steps)?;
                }
                Ok(steps)
            };
            let test = part(made, "condition").map_or(Test::Always, |test| self.test(test));
            steps.push(Step::If(
                test,
                branch("consequence")?,
                branch("alternative")?,
            ));
            return Ok(());
        }
        if ["null", "undefined"].contains(&self.file.text(made)) {
            steps.push(Step::Accept(Test::Never));
            return Ok(());
        }
        // `new Slug(value)`
        if made.kind() == "new_expression" {
            let name = part(made, "constructor").map_or("", |name| self.file.text(name));
            let [value] = arguments(made)[..] else {
                return Err(self.refuse(made, STEP));
            };
            if name != self.ty && !(name == "this" && self.all.classes.contains_key(self.ty)) {
                return Err(self.refuse(made, "cannot tell what this function makes"));
            }
            if let Some(rule) = self.clean(value) {
                steps.push(Step::Clean(rule, self.file.place(value)));
            } else if !self.is_value(value) {
                return Err(self.refuse(value, "cannot tell what this function makes"));
            }
            if let Some(found) = self.constructor() {
                steps.extend(found?);
            }
            steps.push(Step::Accept(Test::Always));
            return Ok(());
        }
        if self.is_value(made) {
            steps.push(Step::Accept(Test::Always));
        } else if let Some(rule) = self.clean(made) {
            steps.push(Step::Clean(rule, self.file.place(made)));
            steps.push(Step::Accept(Test::Always));
        } else if let Some(parsed) = self.parsed(made) {
            steps.extend(parsed?);
            steps.push(Step::Accept(Test::Always));
        } else if let Some(literal) = self.all.constant(self.file, made) {
            steps.push(Step::Make(literal));
        } else {
            return Err(self.refuse(node, "cannot tell what this function makes"));
        }
        Ok(())
    }

    /// The steps of the constructor of the type.
    fn constructor(&self) -> Option<Result<Vec<Step>, Unreadable>> {
        let source = self.all.classes.get(self.ty)?;
        self.at_source(*source, &|body, root| {
            let node = find(body.file, root, "constructor")?;
            let mut inner = Self::new(self.all, body.file, (self.ty, self.base), self.is_whole);
            Some(inner.steps(node, &Returns::Asserts(self.ty.to_owned())))
        })
    }

    fn switch(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let value = part(node, "value").map(|value| self.plain(value));
        let mut last = Vec::new();
        let mut cases = Vec::new();
        let mut waiting = Vec::new();
        for case in part(node, "body").map(children).unwrap_or_default() {
            let wanted = part(case, "value");
            let mut inner = self.inner();
            let mut body = Vec::new();
            let statements = children(case)
                .into_iter()
                .filter(|one| Some(*one) != wanted);
            let statements: Vec<_> = statements.collect();
            for statement in &statements {
                body.extend(inner.block(*statement, returns)?);
            }
            let Some(wanted) = wanted else {
                // A `default` that other cases run into, or that runs into others.
                if !waiting.is_empty() || !ends(&body) {
                    return Err(self.refuse(case, STEP));
                }
                last = body;
                continue;
            };
            let test = value.and_then(|value| self.compared(value, "===", wanted));
            waiting.push(test.unwrap_or_else(|| self.unread(wanted)));
            if statements.is_empty() {
                continue;
            }
            if !ends(&body) {
                return Err(self.refuse(case, STEP));
            }
            let test = waiting.drain(..).reduce(Test::or);
            cases.push((test.unwrap_or(Test::Never), body));
        }
        // `case A:` one after the other, so the last one has the rest inside.
        let all = cases
            .into_iter()
            .rev()
            .fold(last, |rest, (test, body)| vec![Step::If(test, body, rest)]);
        steps.extend(all);
        Ok(())
    }
}

/// Whether no way through these steps goes on after them.
fn ends(steps: &[Step]) -> bool {
    match steps.last() {
        Some(Step::Accept(_) | Step::Make(_)) => true,
        Some(Step::If(_, yes, no)) => ends(yes) && ends(no),
        _ => false,
    }
}
