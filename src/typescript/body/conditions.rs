//! Read the conditions in a function.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::Values;
use crate::code::{Literal, children};
use crate::typescript::body::{Body, CONDITION, Known, Measure, Returns, arguments, find, space};
use crate::typescript::{part, value_of};
use crate::values::amount::Amounts;
use crate::values::checks::{self, Test, compared_with, turned};

impl<'a> Body<'a> {
    pub(super) fn measure(&self, node: Node<'_>) -> Option<Measure> {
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

    pub(super) fn test(&self, node: Node<'_>) -> Test {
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

    pub(super) fn compared(&self, left: Node<'_>, op: &str, right: Node<'_>) -> Option<Test> {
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
    pub(super) fn pattern(&self, node: Node<'_>) -> Option<Test> {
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
    pub(super) fn asserted(&self, node: Node<'_>) -> Option<Test> {
        if let Some(parsed) = self.parsed(node) {
            return checks::test_of(&parsed.ok()?, &self.file.place(node)).ok();
        }
        let name = self.file.text(part(node, "function")?);
        let (_, returns) = self.all.function(name, self.file.path)?;
        self.called(node)
            .filter(|_| matches!(returns, Returns::Asserts(_)))
    }
}
