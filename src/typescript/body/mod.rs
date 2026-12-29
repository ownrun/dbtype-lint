//! Read what a TypeScript function, class or zod schema checks.

mod conditions;
mod schema;
mod steps;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Source, children};
use crate::report::Unreadable;
use crate::rust::Reading;
use crate::typescript::{TypeScript, part};
use crate::values::checks::{self, Step, Test};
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

    /// Whether the value is an argument of this call.
    fn takes_value(&self, node: Node<'_>) -> bool {
        arguments(node).iter().any(|one| self.is_value(*one))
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
