//! Read what a TypeScript function, class or zod schema checks.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, Source, children};
use crate::report::Unreadable;
use crate::rust::Reading;
use crate::typescript::{TypeScript, numbers, part, texts, value_of};
use crate::values::amount::Amounts;
use crate::values::checks::{self, Step, Test, compared_with, turned};
use crate::values::rule::{Rule, Set};

/// What a function gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    /// `boolean`, or `value is Slug`
    Bool(Option<String>),
    /// `asserts value is Slug`
    Asserts(String),
    /// `Slug`, or `Slug | null`
    Made(String),
}

impl Returns {
    /// Of a function, or of the function in a constant.
    pub fn new(file: File<'_>, node: Node<'_>) -> Self {
        let Some(ty) = part(node, "return_type") else {
            return Self::Bool(None);
        };
        let text = file.text(ty).trim_start_matches(':').trim();
        if let Some((start, ty)) = text.split_once(" is ") {
            return match start.starts_with("asserts ") {
                true => Self::Asserts(ty.trim().to_owned()),
                false => Self::Bool(Some(ty.trim().to_owned())),
            };
        }
        let mut parts = text.split('|').map(str::trim);
        let mut parts = parts
            .by_ref()
            .filter(|part| !["null", "undefined", ""].contains(part));
        match (parts.next(), parts.next()) {
            (Some("boolean"), None) => Self::Bool(None),
            (Some(ty), None) => Self::Made(ty.to_owned()),
            _ => Self::Bool(None),
        }
    }

    pub fn ty(&self) -> Option<&str> {
        match self {
            Self::Bool(ty) => ty.as_deref(),
            Self::Asserts(ty) | Self::Made(ty) => Some(ty),
        }
    }
}

/// What a comparison is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    Value,
    Characters,
    /// JavaScript counts an emoji twice.
    Units,
    /// The length of the text without the spaces around it, of which only zero is known.
    Trimmed,
}

#[derive(Debug, Clone)]
enum Known {
    Test(Test),
    Measure(Measure),
}

/// The function that is being read.
pub struct Body<'a> {
    all: &'a TypeScript<'a>,
    file: File<'a>,
    ty: &'a str,
    /// Every value that the type can hold without a rule.
    base: &'a Values,
    names: BTreeSet<String>,
    known: BTreeMap<String, Known>,
    /// Whether something refuses numbers such as 0.5.
    is_whole: &'a Cell<bool>,
    depth: u8,
    is_branch: bool,
}

const CONDITION: &str = "cannot read this condition";
const STEP: &str = "cannot read this step";

/// The spaces that `trim` removes.
fn space() -> Set {
    Set::of(|c| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

impl<'a> Body<'a> {
    pub fn new(
        all: &'a TypeScript<'a>,
        file: File<'a>,
        (ty, base): (&'a str, &'a Values),
        is_whole: &'a Cell<bool>,
    ) -> Self {
        Self {
            all,
            file,
            ty,
            base,
            names: BTreeSet::new(),
            known: BTreeMap::new(),
            is_whole,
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

    /// The same names. What a branch adds to them ends with it.
    fn inner(&self) -> Self {
        Self {
            names: self.names.clone(),
            known: self.known.clone(),
            is_branch: true,
            ..*self
        }
    }

    /// What the steps of a function let through.
    pub fn reading(&self, steps: &[Step], node: Node<'_>) -> Result<Reading, Unreadable> {
        let place = self.file.place(node);
        let mut reading = checks::reading(steps, (self.base, self.base), &place)?;
        if matches!(self.base, Values::Number(_)) && !self.is_whole.get() {
            let what = "this also accepts numbers such as 0.5";
            reading.unread.get_or_insert(Unreadable {
                what: what.to_owned(),
                place,
            });
        }
        Ok(reading)
    }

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

    /// Whether the value is an argument of this call.
    fn takes_value(&self, node: Node<'_>) -> bool {
        arguments(node).iter().any(|one| self.is_value(*one))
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

    /// Read a part of another file.
    fn at_source<T>(
        &self,
        source: Source<'a>,
        read: &dyn Fn(&Self, Node<'_>) -> Option<T>,
    ) -> Option<T> {
        if self.depth > 10 {
            return None;
        }
        let tree = source
            .file
            .parse_part(&source.file.typescript(), source.range)?;
        let mut inner = self.inner();
        inner.file = source.file;
        inner.depth += 1;
        read(&inner, tree.root_node())
    }

    /// The value of a constant, or the expression itself.
    fn with_constant<T>(
        &self,
        node: Node<'_>,
        read: &dyn Fn(&Self, Node<'_>) -> Option<T>,
    ) -> Option<T> {
        let node = self.plain(node);
        if node.kind() != "identifier" {
            return read(self, node);
        }
        let name = self.file.text(node);
        let source = self.all.source(name, self.file.path)?;
        self.at_source(source, &|body, root| {
            let node = find(body.file, root, name)?;
            read(body, part(node, "value")?)
        })
    }

    /// The expression without brackets and types.
    fn plain<'n>(&self, node: Node<'n>) -> Node<'n> {
        let inner = match node.kind() {
            "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression" => children(node).first().copied(),
            "type_assertion" => children(node).last().copied(),
            _ => None,
        };
        inner.map_or(node, |inner| self.plain(inner))
    }

    fn is_value(&self, node: Node<'_>) -> bool {
        self.names.contains(self.file.text(self.plain(node)))
    }

    /// A call without arguments, such as `value.trim()`: the object and the name of the method.
    fn method<'n>(&self, node: Node<'n>) -> Option<(Node<'n>, &'a str)> {
        let function = part(self.plain(node), "function")?;
        let (of, name) = (part(function, "object")?, part(function, "property")?);
        Some((of, self.file.text(name)))
    }

    /// What `value.trim().toLowerCase()` leaves as it is.
    fn clean(&self, node: Node<'_>) -> Option<Rule> {
        let (of, method) = self.method(node)?;
        if !arguments(self.plain(node)).is_empty() {
            return None;
        }
        let own = cleaned(method)?;
        match self.is_value(of) {
            true => Some(own),
            false => Some(self.clean(of)?.and(&own)),
        }
    }

    fn is_trimmed(&self, node: Node<'_>) -> bool {
        let method = self.method(node);
        method.is_some_and(|(of, name)| name == "trim" && self.is_value(of))
    }

    fn measure(&self, node: Node<'_>) -> Option<Measure> {
        let node = self.plain(node);
        if self.is_value(node) {
            return Some(Measure::Value);
        }
        if let Some(Known::Measure(measure)) = self.known.get(self.file.text(node)) {
            return Some(*measure);
        }
        if node.kind() != "member_expression" || self.file.text(part(node, "property")?) != "length"
        {
            return None;
        }
        let of = self.plain(part(node, "object")?);
        // `[...value].length`
        let is_spread = of.kind() == "array"
            && matches!(children(of)[..], [only] if only.kind() == "spread_element"
                && children(only).first().is_some_and(|one| self.is_value(*one)));
        if is_spread {
            Some(Measure::Characters)
        } else if self.is_value(of) {
            Some(Measure::Units)
        } else {
            self.is_trimmed(of).then_some(Measure::Trimmed)
        }
    }

    fn test(&self, node: Node<'_>) -> Test {
        let node = self.plain(node);
        let text = self.file.text(node);
        let read = |node: Option<Node<'_>>| node.map(|node| self.test(node));
        let found = match node.kind() {
            "true" => Some(Test::Always),
            "false" => Some(Test::Never),
            "unary_expression" if text.starts_with('!') => {
                read(part(node, "argument")).map(Test::not)
            }
            "binary_expression" => {
                let op = part(node, "operator").map_or("", |op| self.file.text(op));
                let (left, right) = (part(node, "left"), part(node, "right"));
                match (op, left.zip(right)) {
                    ("&&", _) => read(left).zip(read(right)).map(|(one, two)| one.and(two)),
                    ("||", _) => read(left).zip(read(right)).map(|(one, two)| one.or(two)),
                    (_, Some((left, right))) => self
                        .compared(left, op, right)
                        .or_else(|| self.compared(right, turned(op), left)),
                    _ => None,
                }
            }
            "call_expression" if self.is_trimmed(node) => Some(Test::every(&space()).not()),
            "call_expression" => self.called(node),
            "ternary_expression" => {
                let part = |name: &str| read(part(node, name));
                let all = part("condition").zip(part("consequence").zip(part("alternative")));
                all.map(|(test, (yes, no))| test.clone().and(yes).or(test.not().and(no)))
            }
            // `slugSchema.safeParse(value).success`
            "member_expression" if text.ends_with(".success") => part(node, "object")
                .and_then(|call| self.parsed(call)?.ok())
                .and_then(|steps| checks::test_of(&steps, &self.file.place(node)).ok()),
            _ => match self.known.get(text) {
                Some(Known::Test(test)) => Some(test.clone()),
                // An empty text and zero are false.
                _ => match self.measure(node) {
                    Some(Measure::Value) => self.is_empty().map(Test::not),
                    Some(Measure::Trimmed) => Some(Test::every(&space()).not()),
                    Some(_) => Some(Test::length(&Amounts::from(1))),
                    None => None,
                },
            },
        };
        found.unwrap_or_else(|| self.unread(node))
    }

    fn is_empty(&self) -> Option<Test> {
        match self.base {
            Values::Text(_) => Some(Test::length(&Amounts::one(0))),
            Values::Number(_) => Some(Test::number(&Amounts::one(0))),
            Values::Bytes(_) => None,
        }
    }

    fn compared(&self, left: Node<'_>, op: &str, right: Node<'_>) -> Option<Test> {
        let is_equal = match op {
            "===" | "==" => Some(true),
            "!==" | "!=" => Some(false),
            _ => None,
        };
        let answered = |test: Test| match is_equal {
            Some(true) => Some(test),
            Some(false) => Some(test.not()),
            None => None,
        };
        let (left, right) = (self.plain(left), self.plain(right));
        if ["null", "undefined"].contains(&self.file.text(right)) {
            return answered(Test::Never).filter(|_| self.is_value(left));
        }
        // `value.trim() === value`
        if self.is_value(right)
            && let Some(rule) = self.clean(left)
        {
            return answered(Test::Only(Values::Text(rule), self.refuse(left, CONDITION)));
        }
        let limit = self.all.constant(self.file, right)?;
        if left.kind() == "unary_expression" && self.file.text(left).starts_with("typeof") {
            let kind = match self.base {
                Values::Text(_) => "string",
                Values::Number(_) => "number",
                Values::Bytes(_) => return None,
            };
            let is_same = limit == Literal::Text(kind.to_owned());
            let test = if is_same { Test::Always } else { Test::Never };
            return answered(test)
                .filter(|_| part(left, "argument").is_some_and(|value| self.is_value(value)));
        }
        if self.is_trimmed(left) && limit == Literal::Text(String::new()) {
            return answered(Test::every(&space()));
        }
        let measure = self.measure(left)?;
        if measure == Measure::Value && is_equal.is_some() {
            return answered(Test::listed(&BTreeSet::from([limit]))?);
        }
        let Literal::Number(limit) = limit else {
            return None;
        };
        let amounts = compared_with(op, limit)?;
        match measure {
            Measure::Value => Some(Test::number(&amounts)),
            Measure::Characters => Some(Test::length(&amounts)),
            Measure::Units => Some(Test::units(amounts, 2, self.file.place(left))),
            Measure::Trimmed => match amounts.and(&Amounts::from(0)) {
                found if found == Amounts::one(0) => Some(Test::every(&space())),
                found if found == Amounts::from(1) => Some(Test::every(&space()).not()),
                _ => None,
            },
        }
    }

    /// Calls that answer something about the value.
    fn called(&self, node: Node<'_>) -> Option<Test> {
        let function = part(node, "function")?;
        let name = self.file.text(function);
        let list = arguments(node);
        if self.is_value(*list.first()?) && list.len() == 1 {
            match name {
                "Number.isInteger" | "Number.isSafeInteger" => {
                    self.is_whole.set(true);
                    return Some(Test::Always);
                }
                "Number.isNaN" | "isNaN" => return Some(Test::Never),
                "Number.isFinite" | "isFinite" => return Some(Test::Always),
                _ => {}
            }
            if ["identifier", "member_expression"].contains(&function.kind())
                && let Some((source, returns)) = self.all.function(name, self.file.path)
            {
                return self.at_source(*source, &|body, root| {
                    let node = find(body.file, root, name)?;
                    let mut inner =
                        Self::new(self.all, body.file, (self.ty, self.base), self.is_whole);
                    inner.depth = body.depth;
                    let steps = inner.steps(node, returns).ok()?;
                    checks::test_of(&steps, &body.file.place(node)).ok()
                });
            }
        }
        let (of, method) = self.method(node)?;
        let [argument] = list[..] else {
            return None;
        };
        if self.is_value(of) {
            let Literal::Text(text) = self.all.constant(self.file, argument)? else {
                return None;
            };
            return Test::part(&text, method == "startsWith", method == "endsWith")
                .filter(|_| ["startsWith", "endsWith", "includes"].contains(&method));
        }
        if !self.is_value(argument) {
            return None;
        }
        match method {
            "test" => self.pattern(of),
            "includes" | "has" => {
                let list = value_of(self.file, self.plain(of));
                Test::listed(&self.all.list(&list, self.file.path, 0)?)
            }
            _ => None,
        }
    }

    /// `/^[a-z]+$/i`, `new RegExp("…", "i")`, or a constant with one.
    fn pattern(&self, node: Node<'_>) -> Option<Test> {
        self.with_constant(node, &|body, value| match value.kind() {
            "regex" => {
                let flags = part(value, "flags").map_or("", |flags| body.file.text(flags));
                Test::js_pattern(body.file.text(part(value, "pattern")?), flags)
            }
            "new_expression" if body.file.text(part(value, "constructor")?) == "RegExp" => {
                let mut all = arguments(value).into_iter();
                let mut text = || match body.all.constant(body.file, all.next()?)? {
                    Literal::Text(text) => Some(text),
                    Literal::Number(_) => None,
                };
                let pattern = text()?;
                let has_flags = arguments(value).len() > 1;
                let flags = if has_flags { text()? } else { String::new() };
                Test::js_pattern(&pattern, &flags)
            }
            _ => None,
        })
    }

    /// `assertSlug(value)`, which throws an error if it refuses the value.
    fn asserted(&self, node: Node<'_>) -> Option<Test> {
        if let Some(parsed) = self.parsed(node) {
            return checks::test_of(&parsed.ok()?, &self.file.place(node)).ok();
        }
        let name = self.file.text(part(node, "function")?);
        let (_, returns) = self.all.function(name, self.file.path)?;
        self.called(node)
            .filter(|_| matches!(returns, Returns::Asserts(_)))
    }

    /// The steps of `slugSchema.parse(value)`.
    fn parsed(&self, node: Node<'_>) -> Option<Result<Vec<Step>, Unreadable>> {
        let (of, method) = self.method(node)?;
        let is_parse =
            ["parse", "safeParse"].contains(&method) && self.takes_value(self.plain(node));
        if !is_parse {
            return None;
        }
        Some(self.schema(of).map(|(steps, _)| steps))
    }

    /// The checks of `z.string().min(1)`, and what it holds without them.
    pub fn schema(&self, node: Node<'_>) -> Result<(Vec<Step>, Values), Unreadable> {
        let node = self.plain(node);
        let unknown = || self.refuse(node, "cannot read this schema");
        if node.kind() == "identifier" {
            let found = self.with_constant(node, &|body, value| Some(body.schema(value)));
            return found.unwrap_or_else(|| Err(unknown()));
        }
        let function = part(node, "function").ok_or_else(unknown)?;
        // The chain can start on a new line.
        let name: String = self.file.text(function).split_whitespace().collect();
        let root = name
            .strip_prefix("z.")
            .or_else(|| name.strip_prefix("zod."));
        match root.map(|root| root.strip_prefix("coerce.").unwrap_or(root)) {
            Some("string") => return Ok((Vec::new(), texts())),
            Some("number") => return Ok((Vec::new(), numbers())),
            Some("int") => {
                self.is_whole.set(true);
                return Ok((Vec::new(), numbers()));
            }
            Some("email" | "uuid" | "url" | "cuid" | "cuid2" | "ulid" | "nanoid") => {
                return Ok((vec![Step::Must(self.unread(node))], texts()));
            }
            _ => {}
        }
        let (of, method) = self.method(node).ok_or_else(unknown)?;
        let (mut steps, base) = self.schema(of)?;
        let first = arguments(node).first().copied();
        let limit = || match self.all.constant(self.file, first?)? {
            Literal::Number(number) => Some(number),
            Literal::Text(_) => None,
        };
        let is_text = matches!(base, Values::Text(_));
        let sized = |amounts: Amounts| match is_text {
            true => Test::units(amounts, 2, self.file.place(node)),
            false => Test::number(&amounts),
        };
        let compared = |op: &str, limit: Option<i128>| Some(sized(compared_with(op, limit?)?));
        let part_of = |at_start: bool, at_end: bool| match self.all.constant(self.file, first?)? {
            Literal::Text(text) => Test::part(&text, at_start, at_end),
            Literal::Number(_) => None,
        };
        let test = match method {
            "optional" | "nullable" | "nullish" | "default" | "describe" | "brand" | "catch"
            | "readonly" | "meta" | "finite" => return Ok((steps, base)),
            "int" | "safe" => {
                self.is_whole.set(method == "int" || self.is_whole.get());
                return Ok((steps, base));
            }
            _ if is_text && arguments(node).is_empty() && cleaned(method).is_some() => {
                let rule = cleaned(method).unwrap_or_else(Rule::any);
                steps.push(Step::Clean(rule, self.file.place(node)));
                return Ok((steps, base));
            }
            "transform" | "pipe" | "or" | "and" | "overwrite" => return Err(unknown()),
            "min" | "gte" => compared(">=", limit()),
            "max" | "lte" => compared("<=", limit()),
            "gt" => compared(">", limit()),
            "lt" => compared("<", limit()),
            "length" => compared("==", limit()),
            "nonempty" => compared(">", Some(0)),
            "positive" => compared(">", Some(0)),
            "nonnegative" => compared(">=", Some(0)),
            "negative" => compared("<", Some(0)),
            "nonpositive" => compared("<=", Some(0)),
            "regex" => first.and_then(|pattern| self.pattern(pattern)),
            "startsWith" => part_of(true, false),
            "endsWith" => part_of(false, true),
            "includes" => part_of(false, false),
            "refine" => first.and_then(|check| {
                let mut inner = Self::new(self.all, self.file, (self.ty, self.base), self.is_whole);
                inner.depth = self.depth + 1;
                let steps = inner.steps(check, &Returns::Bool(None)).ok()?;
                checks::test_of(&steps, &self.file.place(check)).ok()
            }),
            _ => None,
        };
        steps.push(Step::Must(test.unwrap_or_else(|| {
            Test::Unread(Unreadable {
                what: format!("cannot read the check `{method}`"),
                place: self.file.place(part(function, "property").unwrap_or(node)),
            })
        })));
        Ok((steps, base))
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

/// What a method of a text leaves as it is.
fn cleaned(method: &str) -> Option<Rule> {
    match method {
        "trim" => Some(Rule::trimmed(&space())),
        "toLowerCase" => Some(Rule::every(Set::of(|c| c.to_lowercase().eq([c])))),
        "toUpperCase" => Some(Rule::every(Set::of(|c| c.to_uppercase().eq([c])))),
        _ => None,
    }
}

/// The arguments of a call.
fn arguments(node: Node<'_>) -> Vec<Node<'_>> {
    part(node, "arguments").map(children).unwrap_or_default()
}

/// The function, method or constant of this name. A constant with a function is that function.
pub fn find<'n>(file: File<'_>, root: Node<'n>, name: &str) -> Option<Node<'n>> {
    let last = name.rsplit('.').next().unwrap_or(name);
    let mut open = vec![root];
    while let Some(node) = open.pop() {
        let kinds = [
            "function_declaration",
            "method_definition",
            "variable_declarator",
        ];
        if kinds.contains(&node.kind())
            && part(node, "name").is_some_and(|own| file.text(own) == last)
        {
            let value = part(node, "value");
            let function = value
                .filter(|value| ["arrow_function", "function_expression"].contains(&value.kind()));
            return Some(function.unwrap_or(node));
        }
        open.extend(children(node));
    }
    None
}
