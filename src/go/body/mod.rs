//! Read what a Go function checks, such as `NewSlug` or `IsValid`.

mod conditions;
mod tag;

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Source, children};
use crate::go::body::conditions::part_list;
use crate::go::{Package, basic, only_input};
use crate::report::{Place, Unreadable};
use crate::values::checks::{Step, Test};

pub use crate::go::body::tag::tag;

/// What a function gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    Bool,
    Error,
    /// `(Slug, error)` or `(Slug, bool)`
    Made {
        ty: String,
        is_error: bool,
    },
}

impl Returns {
    pub fn new(text: &str) -> Option<Self> {
        match text {
            "bool" => return Some(Self::Bool),
            "error" => return Some(Self::Error),
            _ => {}
        }
        let parts = text.strip_prefix('(')?.strip_suffix(')')?.split(',');
        // The results can have names.
        let parts = parts.filter_map(|part| part.split_whitespace().last());
        match parts.collect::<Vec<_>>()[..] {
            ["error"] => Some(Self::Error),
            ["bool"] => Some(Self::Bool),
            [ty, last @ ("error" | "bool")] => Some(Self::Made {
                ty: ty.trim_start_matches('*').to_owned(),
                is_error: last == "error",
            }),
            _ => None,
        }
    }
}

/// What is known about a variable of the function.
#[derive(Debug, Clone)]
enum Known {
    /// A `bool`, or an `error` that is `nil` if the test is true.
    Test(Test),
    Measure(Measure),
}

/// What a comparison is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    Value,
    Characters,
    Bytes,
    /// The length of the text without the spaces around it, of which only zero is known.
    Trimmed,
}

/// The function that is being read.
pub struct Body<'a> {
    package: &'a Package<'a>,
    file: File<'a>,
    ty: &'a str,
    /// The field of a struct that holds the value.
    field: Option<&'a str>,
    /// What the code calls the value.
    names: BTreeSet<String>,
    known: BTreeMap<String, Known>,
    depth: u8,
    /// Inside of an `if`, a change to a variable is only made sometimes.
    is_branch: bool,
}

const CONDITION: &str = "cannot read this condition";
const STEP: &str = "cannot read this step";

impl<'a> Body<'a> {
    pub fn new(
        package: &'a Package<'a>,
        file: File<'a>,
        ty: &'a str,
        field: Option<&'a str>,
    ) -> Self {
        Self {
            package,
            file,
            ty,
            field,
            names: BTreeSet::new(),
            known: BTreeMap::new(),
            depth: 0,
            is_branch: false,
        }
    }

    fn refuse(&self, node: Node<'_>, what: &str) -> Unreadable {
        Unreadable {
            what: what.to_owned(),
            place: self.file.place(node),
        }
    }

    fn unread(&self, node: Node<'_>) -> Test {
        Test::Unread(self.refuse(node, CONDITION))
    }

    /// The steps of the function, all values that it can get if they are not those of the type, and
    /// the place of its name.
    pub fn steps(
        &mut self,
        source: Source<'a>,
        returns: &Returns,
    ) -> Result<(Vec<Step>, Option<Values>, Place), Unreadable> {
        let gone = || Unreadable {
            what: "cannot read this function".to_owned(),
            place: Place {
                path: std::sync::Arc::clone(source.file.path),
                line: source.range.start_point.row + 1,
                column: 1,
                width: 4,
            },
        };
        let grammar = tree_sitter_go::LANGUAGE.into();
        let tree = source.file.parse_part(&grammar, source.range);
        let tree = tree.ok_or_else(gone)?;
        let node = children(tree.root_node()).first().copied();
        let node = node.filter(|node| !node.has_error()).ok_or_else(gone)?;
        let part = |name: &str| node.child_by_field_name(name).ok_or_else(gone);
        let (name, body) = (part("name")?, part("body")?);
        let receiver = node.child_by_field_name("receiver");
        let input = match receiver {
            Some(receiver) if children(part("parameters")?).is_empty() => {
                let input = children(receiver).first().copied();
                input.and_then(|input| input.child_by_field_name("type"))
            }
            Some(_) => None,
            None => only_input(node),
        };
        let input =
            input.ok_or_else(|| self.refuse(name, "this function does not take one value"))?;
        let ty = self.file.text(input).trim_start_matches('*');
        let given = basic(ty).filter(|values| !matches!(values, Values::Bytes(_)));
        if given.is_none() && ty != self.ty {
            return Err(self.refuse(input, "this function takes something else"));
        }
        let own = input
            .parent()
            .and_then(|input| input.child_by_field_name("name"));
        if let Some(own) = own {
            let own = self.file.text(own);
            self.names.insert(match self.field {
                Some(field) if ty == self.ty => format!("{own}.{field}"),
                _ => own.to_owned(),
            });
        }
        Ok((self.block(body, returns)?, given, self.file.place(name)))
    }

    fn block(&mut self, node: Node<'_>, returns: &Returns) -> Result<Vec<Step>, Unreadable> {
        let mut steps = Vec::new();
        let lists = children(node).into_iter().flat_map(|one| match one.kind() {
            "statement_list" => children(one),
            _ => vec![one],
        });
        for statement in lists {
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
        let part = |name: &str| node.child_by_field_name(name);
        match node.kind() {
            "return_statement" => self.answer(node, returns, steps),
            "if_statement" => {
                if let Some(first) = part("initializer") {
                    self.statement(first, returns, steps)?;
                }
                let test = part("condition").map_or(Test::Always, |test| self.test(test));
                let branch = |name: &str| {
                    let Some(node) = node.child_by_field_name(name) else {
                        return Ok(Vec::new());
                    };
                    let mut inner = self.inner();
                    if node.kind() == "if_statement" {
                        let mut steps = Vec::new();
                        inner.statement(node, returns, &mut steps)?;
                        return Ok(steps);
                    }
                    inner.block(node, returns)
                };
                steps.push(Step::If(
                    test,
                    branch("consequence")?,
                    branch("alternative")?,
                ));
                Ok(())
            }
            "short_var_declaration" | "assignment_statement" => {
                let lists = part("left").zip(part("right"));
                let Some((left, right)) = lists else {
                    return Err(self.refuse(node, STEP));
                };
                self.assign(node, (&children(left), &children(right)), steps)
            }
            "expression_switch_statement" => self.switch(node, returns, steps),
            "for_statement" => {
                let Some(set) = self.every(node) else {
                    return self.harmless(node, returns, steps);
                };
                steps.push(Step::Must(Test::every(&set)));
                Ok(())
            }
            "expression_statement" if self.file.text(node).starts_with("panic(") => {
                steps.push(Step::Accept(Test::Never));
                Ok(())
            }
            _ => self.harmless(node, returns, steps),
        }
    }

    /// The same names. What a branch adds to them ends with it.
    fn inner(&self) -> Self {
        Self {
            names: self.names.clone(),
            known: self.known.clone(),
            is_branch: true,
            ..*self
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
            let left = node.child_by_field_name("left");
            let changes = matches!(
                node.kind(),
                "assignment_statement" | "short_var_declaration"
            ) && left.is_some_and(|left| {
                let mut names = children(left).into_iter();
                names.any(|name| {
                    let name = self.file.text(name);
                    self.names.contains(name) || self.known.contains_key(name)
                })
            });
            let mut answer = Vec::new();
            if node.kind() == "return_statement" {
                self.inner().answer(node, returns, &mut answer)?;
                calls = true;
            }
            let refuses = matches!(answer[..], [] | [Step::Accept(Test::Never)]);
            if changes || !refuses || node.kind() == "goto_statement" {
                return Err(self.refuse(node, STEP));
            }
            // `mustBeShort(s)` can stop the program.
            calls |= node.kind() == "call_expression"
                && part_list(node).iter().any(|one| self.is_value(*one));
            open.extend(children(node));
        }
        if calls {
            steps.push(Step::Must(Test::Unread(self.refuse(node, STEP))));
        }
        Ok(())
    }

    fn assign(
        &mut self,
        node: Node<'_>,
        (left, right): (&[Node<'_>], &[Node<'_>]),
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let names: Vec<_> = left
            .iter()
            .map(|one| self.file.text(*one).to_owned())
            .collect();
        let is_later = |name: &String| self.is_branch && self.known.contains_key(name);
        let is_known = names.iter().any(|name| {
            self.names.contains(name) || (node.kind() == "assignment_statement" && is_later(name))
        });
        names.iter().for_each(|name| {
            self.known.remove(name);
        });
        let ([name, ..], [value]) = (&names[..], right) else {
            return match is_known {
                true => Err(self.refuse(node, STEP)),
                false => Ok(()),
            };
        };
        if names.len() == 1 {
            if self.is_value(*value) {
                self.names.insert(name.clone());
                return Ok(());
            }
            if let Some(rule) = self.clean(*value) {
                self.names = BTreeSet::from([name.clone()]);
                self.known.clear();
                steps.push(Step::Clean(rule, self.file.place(*value)));
                return Ok(());
            }
        }
        if is_known {
            return Err(self.refuse(node, STEP));
        }
        let known = match &names[..] {
            [_] => match self.measure(*value) {
                Some(measure) => Some(Known::Measure(measure)),
                None => match self.test(*value) {
                    Test::Unread(_) => None,
                    test => Some(Known::Test(test)),
                },
            },
            // `_, ok := allowed[s]`, `_, err := ParseSlug(s)`
            [.., last] => {
                let test = self
                    .looked_up(*value, false)
                    .or_else(|| self.called(*value));
                test.map(Known::Test).inspect(|known| {
                    self.known.insert(last.clone(), known.clone());
                });
                return Ok(());
            }
            [] => None,
        };
        if let Some(known) = known {
            self.known.insert(name.clone(), known);
        }
        Ok(())
    }

    fn answer(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let values: Vec<_> = children(node).into_iter().flat_map(children).collect();
        let test = match (returns, &values[..]) {
            (Returns::Bool, [value]) => self.test(*value),
            (Returns::Error, [value]) => self.is_nil(*value),
            (Returns::Made { is_error, .. }, [made, last]) => {
                let test = match is_error {
                    true => self.is_nil(*last),
                    false => self.test(*last),
                };
                if matches!(test, Test::Never) {
                    test
                } else {
                    return self.make(*made, test, steps);
                }
            }
            // `return ParseSlug(s)`
            (Returns::Made { .. }, [value]) => {
                self.called(*value).unwrap_or_else(|| self.unread(*value))
            }
            _ => return Err(self.refuse(node, STEP)),
        };
        steps.push(Step::Accept(test));
        Ok(())
    }

    /// `return Slug(s), nil`
    fn make(&self, node: Node<'_>, test: Test, steps: &mut Vec<Step>) -> Result<(), Unreadable> {
        let made = self.unwrapped(node);
        if self.is_value(made) {
            steps.push(Step::Accept(test));
            return Ok(());
        }
        if let Some(literal) = self.package.constant(self.file, made) {
            steps.extend([Step::Must(test), Step::Make(literal)]);
            return Ok(());
        }
        match self.clean(made) {
            Some(rule) => {
                steps.push(Step::Clean(rule, self.file.place(made)));
                steps.push(Step::Accept(test));
                Ok(())
            }
            None => Err(self.refuse(node, "cannot tell what this function makes")),
        }
    }

    /// The value in `&Slug{value: s}`.
    fn unwrapped<'n>(&self, node: Node<'n>) -> Node<'n> {
        let inner = match node.kind() {
            "unary_expression" if self.file.text(node).starts_with('&') => {
                node.child_by_field_name("operand")
            }
            "composite_literal" => {
                node.child_by_field_name("body")
                    .and_then(|body| match children(body)[..] {
                        [only] if only.kind() == "keyed_element" => {
                            only.child_by_field_name("value")
                        }
                        [only] => Some(only),
                        _ => None,
                    })
            }
            "literal_element" => children(node).first().copied(),
            _ => None,
        };
        inner.map_or(node, |inner| self.unwrapped(inner))
    }

    fn switch(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let value = node.child_by_field_name("value");
        if let Some(first) = node.child_by_field_name("initializer") {
            self.statement(first, returns, steps)?;
        }
        let mut last = Vec::new();
        let mut cases = Vec::new();
        for case in children(node) {
            let mut inner = self.inner();
            let mut body = Vec::new();
            let lists = children(case).into_iter();
            for statement in lists
                .filter(|one| one.kind() == "statement_list")
                .flat_map(children)
            {
                if statement.kind() == "fallthrough_statement" {
                    return Err(self.refuse(statement, STEP));
                }
                inner.statement(statement, returns, &mut body)?;
            }
            match case.kind() {
                "default_case" => last = body,
                "expression_case" => {
                    let wanted = case.child_by_field_name("value").map(children);
                    let tests = wanted
                        .unwrap_or_default()
                        .into_iter()
                        .map(|wanted| match value {
                            Some(value) => self
                                .compared(value, "==", wanted)
                                .unwrap_or_else(|| self.unread(wanted)),
                            None => self.test(wanted),
                        });
                    cases.push((tests.reduce(Test::or).unwrap_or(Test::Never), body));
                }
                _ => {}
            }
        }
        // `case A, B:` one after the other, so the last one has the rest inside.
        let all = cases
            .into_iter()
            .rev()
            .fold(last, |rest, (test, body)| vec![Step::If(test, body, rest)]);
        steps.extend(all);
        Ok(())
    }
}
