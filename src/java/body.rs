//! Read what the constructor of a Java or Kotlin class checks, such as `require(value.length < 9)`.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::code::{File, Literal, children};
use crate::java::model::Value;
use crate::java::tree::{is_kotlin, modifiers, value_of};
use crate::report::Unreadable;
use crate::values::amount::Amounts;
use crate::values::checks::{Step, Test, compared_with, turned};
use crate::values::rule::{Rule, Set};

/// The class with one value that is being read.
pub struct Body<'a> {
    pub file: File<'a>,
    /// The field that holds the value.
    pub field: &'a str,
    pub is_text: bool,
    /// Finds what a constant is.
    pub literal: &'a dyn Fn(&Value) -> Option<Literal>,
    /// Finds the text of a `Pattern` or `Regex`.
    pub pattern: &'a dyn Fn(&Value) -> Option<String>,
    /// What the constructor calls the value.
    pub names: BTreeSet<String>,
}

type Steps = Result<Vec<Step>, Unreadable>;

/// What a comparison is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    Value,
    Length,
}

/// `Character.isWhitespace` in Java, and `isWhitespace` in Kotlin.
fn is_blank(c: char, is_kotlin: bool) -> bool {
    match c {
        '\u{1c}'..='\u{1f}' => true,
        '\u{85}' => false,
        '\u{a0}' | '\u{2007}' | '\u{202f}' => is_kotlin,
        c => c.is_whitespace(),
    }
}

fn body_of(node: Node<'_>) -> Vec<Node<'_>> {
    let body = node.child_by_field_name("body");
    body.map(children).unwrap_or_default()
}

const CONDITION: &str = "cannot read this condition";
const STEP: &str = "cannot read this step";

impl Body<'_> {
    /// Every way to make the class goes through these steps.
    pub fn steps(&mut self, class: Node<'_>) -> Steps {
        match is_kotlin(self.file.path) {
            true => self.kotlin(class),
            false => self.java(class),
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

    fn has(&self, node: Node<'_>, words: &[&str]) -> bool {
        let all = modifiers(self.file, node);
        all.iter().any(|word| words.contains(&word.as_str()))
    }

    fn kotlin(&mut self, class: Node<'_>) -> Steps {
        let parts = children(class);
        let find = |kind: &str| parts.iter().copied().find(|part| part.kind() == kind);
        let Some(constructor) = find("primary_constructor") else {
            return Err(self.refuse(class, "this class has no main constructor"));
        };
        if self.has(constructor, &["private", "protected"]) {
            return Err(self.refuse(constructor, "only functions of the class can make it"));
        }
        let inputs: Vec<_> = children(constructor)
            .into_iter()
            .flat_map(children)
            .collect();
        let inputs: Vec<_> = inputs
            .iter()
            .filter(|one| one.kind() == "class_parameter")
            .collect();
        let is_kept = |input: &Node<'_>| {
            let mut words = input
                .children(&mut input.walk())
                .collect::<Vec<_>>()
                .into_iter();
            let is_value = words.any(|word| word.kind() == "val");
            is_value && words.any(|word| self.file.text(word) == self.field)
        };
        if !matches!(inputs[..], [one] if is_kept(one)) {
            return Err(self.refuse(constructor, "the constructor does not only take the value"));
        }
        self.names.insert(self.field.to_owned());
        self.names.insert(format!("this.{}", self.field));
        let body = find("class_body").map(children).unwrap_or_default();
        let checks = body
            .into_iter()
            .filter(|part| part.kind() == "anonymous_initializer");
        let steps = checks.flat_map(children).map(|block| self.statement(block));
        steps.collect::<Result<Vec<_>, _>>().map(|all| all.concat())
    }

    fn java(&mut self, class: Node<'_>) -> Steps {
        let parts = body_of(class);
        // `this(...)` goes on with another constructor.
        let goes_on = |node: &Node<'_>| {
            let first = body_of(*node).first().copied();
            let first = first.and_then(|first| first.child_by_field_name("constructor"));
            first.is_some_and(|first| first.kind() == "this")
        };
        let kinds = ["constructor_declaration", "compact_constructor_declaration"];
        let makers = parts.iter().filter(|part| kinds.contains(&part.kind()));
        let makers: Vec<_> = makers.filter(|node| !goes_on(node)).collect();
        let is_record = class.kind() == "record_declaration";
        let maker = match makers[..] {
            [] if is_record => return Ok(Vec::new()),
            [only] => *only,
            _ => return Err(self.refuse(class, "this class does not have one constructor")),
        };
        if self.has(maker, &["private", "protected"]) {
            return Err(self.refuse(maker, "only functions of the class can make it"));
        }
        let is_fixed = parts.iter().all(|part| {
            part.kind() != "field_declaration" || self.has(*part, &["final", "static"])
        });
        if !is_fixed {
            return Err(self.refuse(class, "code can change the value later"));
        }
        let is_compact = maker.kind() == "compact_constructor_declaration";
        if is_compact {
            self.names.insert(self.field.to_owned());
        } else {
            let inputs = maker.child_by_field_name("parameters").map(children);
            let input = match inputs.as_deref() {
                Some([only]) => only
                    .child_by_field_name("type")
                    .zip(only.child_by_field_name("name")),
                _ => None,
            };
            let texts = ["String", "java.lang.String"];
            let numbers = [
                "int", "long", "short", "byte", "Integer", "Long", "Short", "Byte",
            ];
            let wanted: &[&str] = if self.is_text { &texts } else { &numbers };
            let Some((_, name)) = input.filter(|(ty, _)| wanted.contains(&self.file.text(*ty)))
            else {
                return Err(self.refuse(maker, "the constructor does not only take the value"));
            };
            self.names.insert(self.file.text(name).to_owned());
        }
        let own = format!("this.{}", self.field);
        // The names of the field, once it has the value. An input can hide it.
        let mut stored = BTreeSet::from([own.clone()]);
        if is_compact || !self.names.contains(self.field) {
            stored.insert(self.field.to_owned());
        }
        let mut steps = Vec::new();
        let mut is_stored = is_compact;
        for part in body_of(maker) {
            // `this.value = value;` or `value = value.trim();`
            let set = children(part).first().and_then(|set| {
                let left = self.file.text(set.child_by_field_name("left")?);
                Some((left.to_owned(), set.child_by_field_name("right")?))
            });
            let set = set.filter(|_| part.kind() == "expression_statement");
            let Some((left, right)) = set else {
                steps.extend(self.statement(part)?);
                continue;
            };
            let clean = self.clean(right);
            let is_store = !is_stored && stored.contains(&left);
            let is_again = self.names.contains(&left) && (!is_stored || is_compact);
            if !(is_store && (clean.is_some() || self.is_value(right)))
                && !(is_again && clean.is_some())
            {
                return Err(self.refuse(part, STEP));
            }
            is_stored |= is_store;
            if let Some(rule) = clean {
                steps.push(Step::Clean(rule, self.file.place(right)));
                self.names.clear();
            }
            match is_store {
                true => self.names.extend(stored.iter().cloned()),
                false => drop(self.names.insert(left)),
            }
        }
        match is_stored {
            true => Ok(steps),
            false => Err(self.refuse(maker, "cannot tell what this stores")),
        }
    }

    fn statement(&self, node: Node<'_>) -> Steps {
        let parts = children(node);
        Ok(match (node.kind(), &parts[..]) {
            ("block", _) => {
                let all = parts.into_iter().map(|part| self.statement(part));
                all.collect::<Result<Vec<_>, _>>()?.concat()
            }
            ("expression_statement", [only]) => self.statement(*only)?,
            // `super()`
            ("explicit_constructor_invocation", [_, list]) if children(*list).is_empty() => {
                Vec::new()
            }
            ("if_statement" | "if_expression", [condition, yes, rest @ ..]) => {
                let no = rest.first().map(|no| self.statement(*no)).transpose()?;
                vec![Step::If(
                    self.test(*condition),
                    self.statement(*yes)?,
                    no.unwrap_or_default(),
                )]
            }
            ("throw_statement" | "throw_expression", _) => vec![Step::Accept(Test::Never)],
            ("method_invocation" | "call_expression", _) => self.call(node)?,
            _ => vec![self.other(node)?],
        })
    }

    /// `require(value.length < 9) { "too long" }`
    fn call(&self, node: Node<'_>) -> Steps {
        let call = match children(node)[..] {
            [inner, lambda] if lambda.kind() == "annotated_lambda" => inner,
            _ => node,
        };
        let Some((owner, name, arguments)) = self.parts(call) else {
            return Ok(vec![self.other(node)?]);
        };
        let owner = owner.map(|owner| self.file.text(owner));
        Ok(match (owner, name, &arguments[..]) {
            (None, "require" | "check", [test]) if is_kotlin(self.file.path) => {
                vec![Step::Must(self.test(*test))]
            }
            (Some("Preconditions") | None, "checkArgument", [test, ..])
            | (Some("Assert" | "Validate"), "isTrue", [test, ..]) => {
                vec![Step::Must(self.test(*test))]
            }
            (Some("Objects"), "requireNonNull", [value, ..])
            | (None, "requireNotNull" | "checkNotNull", [value])
                if self.is_value(*value) =>
            {
                Vec::new()
            }
            _ => vec![self.other(node)?],
        })
    }

    /// A step that may refuse the value. One that can change it, or end the constructor, is worse.
    fn other(&self, node: Node<'_>) -> Result<Step, Unreadable> {
        fn has_change(node: Node<'_>) -> bool {
            let changes = [
                "assignment",
                "assignment_expression",
                "update_expression",
                "return_statement",
                "return_expression",
            ];
            changes.contains(&node.kind()) || children(node).into_iter().any(has_change)
        }
        // `val value = value.trim()` gives the name to another text.
        let names = |part: &Node<'_>| {
            let name = part
                .child_by_field_name("name")
                .or_else(|| children(*part).first().copied());
            name.is_some_and(|name| self.names.contains(self.file.text(name)))
        };
        let is_variable =
            ["local_variable_declaration", "property_declaration"].contains(&node.kind());
        let hides = is_variable && children(node).iter().any(names);
        match has_change(node) || hides {
            true => Err(self.refuse(node, STEP)),
            false => Ok(Step::Must(Test::Unread(self.refuse(node, STEP)))),
        }
    }

    /// What `value.trim().toLowerCase()` leaves as it is.
    fn clean(&self, node: Node<'_>) -> Option<Rule> {
        let (owner, name, arguments) = self.parts(node)?;
        let is_plain = match arguments[..] {
            [] => true,
            [only] => {
                ["Locale.ROOT", "Locale.ENGLISH", "Locale.US"].contains(&self.file.text(only))
            }
            _ => false,
        };
        let own = match name {
            "trim" => Rule::trimmed(&Set::of(|c| c <= ' ')),
            "strip" => Rule::trimmed(&Set::of(|c| is_blank(c, false))),
            "toLowerCase" => Rule::every(Set::of(|c| c.to_lowercase().eq([c]))),
            "toUpperCase" => Rule::every(Set::of(|c| c.to_uppercase().eq([c]))),
            _ => return None,
        };
        let owner = owner.filter(|_| is_plain && self.is_text)?;
        match self.is_value(owner) {
            true => Some(own),
            false => Some(self.clean(owner)?.and(&own)),
        }
    }

    fn is_value(&self, node: Node<'_>) -> bool {
        self.names.contains(self.file.text(node))
    }

    /// `owner.name(arguments)`
    fn parts<'n>(&self, node: Node<'n>) -> Option<(Option<Node<'n>>, &str, Vec<Node<'n>>)> {
        if node.kind() == "method_invocation" {
            let list = node.child_by_field_name("arguments").map(children)?;
            let name = node.child_by_field_name("name")?;
            return Some((
                node.child_by_field_name("object"),
                self.file.text(name),
                list,
            ));
        }
        let [called, list] = children(node)[..] else {
            return None;
        };
        if node.kind() != "call_expression" || list.kind() != "value_arguments" {
            return None;
        }
        // An argument with a name has two parts.
        let arguments = children(list)
            .into_iter()
            .map(|one| match children(one)[..] {
                [only] => Some(only),
                _ => None,
            });
        let arguments = arguments.collect::<Option<_>>()?;
        match (called.kind(), &children(called)[..]) {
            ("identifier", _) => Some((None, self.file.text(called), arguments)),
            ("navigation_expression", [owner, name]) => {
                Some((Some(*owner), self.file.text(*name), arguments))
            }
            _ => None,
        }
    }

    fn test(&self, node: Node<'_>) -> Test {
        match self.file.text(node) {
            "true" => return Test::Always,
            "false" => return Test::Never,
            _ => {}
        }
        let operator = node.child_by_field_name("operator");
        let operator = operator.map_or("", |operator| self.file.text(operator));
        let parts = children(node);
        let test = match (node.kind(), operator, &parts[..]) {
            ("parenthesized_expression", _, [inner]) => return self.test(*inner),
            ("unary_expression", "!", [inner]) => return self.test(*inner).not(),
            ("binary_expression", "&&", [one, two]) => return self.test(*one).and(self.test(*two)),
            ("binary_expression", "||", [one, two]) => return self.test(*one).or(self.test(*two)),
            ("binary_expression", _, [left, right]) => self.compared(*left, operator, *right),
            ("in_expression", _, [left, range]) => {
                let is_not = node
                    .children(&mut node.walk())
                    .any(|part| part.kind() == "!in");
                let test = self.between(*left, *range);
                test.map(|test| if is_not { test.not() } else { test })
            }
            // `value matches PATTERN`
            ("infix_expression", _, [value, name, pattern])
                if self.file.text(*name) == "matches" && self.is_value(*value) =>
            {
                self.matches(*pattern)
            }
            ("method_invocation" | "call_expression", ..) => self.asked(node),
            _ => None,
        };
        test.unwrap_or_else(|| self.unread(node))
    }

    fn matches(&self, pattern: Node<'_>) -> Option<Test> {
        let text = (self.pattern)(&value_of(self.file, pattern))?;
        Test::java_pattern(&text).filter(|_| self.is_text)
    }

    fn number(&self, node: Node<'_>) -> Option<i128> {
        match (self.literal)(&value_of(self.file, node))? {
            Literal::Number(number) => Some(number),
            Literal::Text(_) => None,
        }
    }

    fn measure(&self, node: Node<'_>) -> Option<Measure> {
        if self.is_value(node) {
            return Some(Measure::Value);
        }
        let owner = match (node.kind(), &children(node)[..]) {
            ("navigation_expression", [owner, name]) if self.file.text(*name) == "length" => *owner,
            ("method_invocation", _) => match self.parts(node)? {
                (Some(owner), "length", arguments) if arguments.is_empty() => owner,
                _ => return None,
            },
            _ => return None,
        };
        (self.is_text && self.is_value(owner)).then_some(Measure::Length)
    }

    fn sized(&self, node: Node<'_>, amounts: Amounts) -> Option<Test> {
        match self.measure(node)? {
            Measure::Length => Some(Test::units(amounts, 2, self.file.place(node))),
            Measure::Value => (!self.is_text).then(|| Test::number(&amounts)),
        }
    }

    fn compared(&self, left: Node<'_>, operator: &str, right: Node<'_>) -> Option<Test> {
        let (node, operator, other) = match self.measure(left) {
            Some(_) => (left, operator, right),
            None => (right, turned(operator), left),
        };
        let measure = self.measure(node)?;
        let is_same = match operator {
            "==" => Some(true),
            "!=" => Some(false),
            _ => None,
        };
        // Whether a column can be NULL is another question.
        if self.file.text(other) == "null" && measure == Measure::Value {
            return is_same.map(|is_same| if is_same { Test::Never } else { Test::Always });
        }
        // In Java, `==` asks whether two texts are one object.
        if self.is_text && measure == Measure::Value {
            let text = (self.literal)(&value_of(self.file, other))?;
            let test = Test::listed(&BTreeSet::from([text]))?;
            let is_same = is_same.filter(|_| is_kotlin(self.file.path))?;
            return Some(if is_same { test } else { test.not() });
        }
        self.sized(node, compared_with(operator, self.number(other)?)?)
    }

    /// `value.length in 1..9`
    fn between(&self, value: Node<'_>, range: Node<'_>) -> Option<Test> {
        let (from, to) = match (range.kind(), &children(range)[..]) {
            ("range_expression", [from, to]) => {
                let is_open = range
                    .children(&mut range.walk())
                    .any(|part| part.kind() == "..<");
                (self.number(*from)?, self.number(*to)? - i128::from(is_open))
            }
            ("infix_expression", [from, name, to]) if self.file.text(*name) == "until" => {
                (self.number(*from)?, self.number(*to)? - 1)
            }
            _ => return None,
        };
        self.sized(value, Amounts::new([(from, to)]))
    }

    fn asked(&self, node: Node<'_>) -> Option<Test> {
        let (owner, name, arguments) = self.parts(node)?;
        let owner = owner?;
        // The grammar reads `!value.isBlank()` as `(!value).isBlank()`.
        if let ("unary_expression", [inner]) = (owner.kind(), &children(owner)[..])
            && self.file.text(owner).starts_with('!')
        {
            return self.asked_of(*inner, name, &arguments).map(Test::not);
        }
        self.asked_of(owner, name, &arguments)
    }

    fn asked_of(&self, owner: Node<'_>, name: &str, arguments: &[Node<'_>]) -> Option<Test> {
        if !self.is_text {
            return None;
        }
        let is_kotlin = is_kotlin(self.file.path);
        let text = |node: &Node<'_>| match (self.literal)(&value_of(self.file, *node))? {
            Literal::Text(text) => Some(text),
            Literal::Number(_) => None,
        };
        let is_blank = |c: char| is_blank(c, is_kotlin);
        if self.is_value(owner) {
            return match (name, arguments) {
                ("isEmpty", []) => Some(Test::length(&Amounts::one(0))),
                ("isNotEmpty", []) => Some(Test::length(&Amounts::one(0)).not()),
                ("isBlank", []) => Some(Test::every(&Set::of(is_blank))),
                ("isNotBlank", []) => Some(Test::every(&Set::of(is_blank)).not()),
                ("matches", [pattern]) => self.matches(*pattern),
                ("startsWith", [part]) => Test::part(&text(part)?, true, false),
                ("endsWith", [part]) => Test::part(&text(part)?, false, true),
                ("contains", [part]) => Test::part(&text(part)?, false, false),
                ("equals", [other]) => Test::listed(&BTreeSet::from([Literal::Text(text(other)?)])),
                _ => None,
            };
        }
        match (name, arguments) {
            // `PATTERN.matches(value)` of a `Regex`
            ("matches", [value]) if is_kotlin && self.is_value(*value) => self.matches(owner),
            ("matches", [pattern, value])
                if self.file.text(owner) == "Pattern" && self.is_value(*value) =>
            {
                self.matches(*pattern)
            }
            // `PATTERN.matcher(value).matches()`
            ("matches", []) => match self.parts(owner)? {
                (Some(pattern), "matcher", values) if matches!(values[..], [value] if self.is_value(value)) => {
                    self.matches(pattern)
                }
                _ => None,
            },
            _ => None,
        }
    }
}
