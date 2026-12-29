//! Read the constants of Go, and find the values of a type that has some.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, children, unescaped, values_of, whole_number};
use crate::go::Package;
use crate::report::{Place, Unreadable};
use crate::rust::Definition;

/// The value of a constant, before the other files are read.
#[derive(Debug, Clone)]
pub enum Value {
    Literal(Literal),
    Iota,
    Name(String),
    /// `Status("new")`
    Made(String, Box<Value>),
    Binary(char, Box<Value>, Box<Value>),
    /// `1 << iota` is for numbers that are added up.
    Shift,
    Unknown,
}

#[derive(Debug, Clone)]
pub(super) struct Constant {
    name: String,
    ty: Option<String>,
    value: Value,
    iota: i128,
    place: Place,
}

impl<'a> Package<'a> {
    pub(super) fn read_constants(&mut self, file: File<'a>, node: Node<'_>) {
        // A line without a value repeats the one before.
        let mut before: (Option<String>, Vec<Value>) = (None, Vec::new());
        let specs = children(node).into_iter();
        let specs = specs.filter(|spec| spec.kind() == "const_spec");
        for (iota, spec) in (0..).zip(specs) {
            if let Some(value) = spec.child_by_field_name("value") {
                let ty = spec.child_by_field_name("type");
                let values = children(value).into_iter().map(|one| value_of(file, one));
                before = (
                    ty.map(|ty| file.text(ty).to_owned()),
                    values.collect::<Vec<_>>(),
                );
            }
            let mut cursor = spec.walk();
            let names = spec.children_by_field_name("name", &mut cursor);
            let names: Vec<_> = names.filter(|name| name.is_named()).collect();
            for (at, name) in names.into_iter().enumerate() {
                self.constants.push(Constant {
                    name: file.text(name).to_owned(),
                    ty: before.0.clone(),
                    value: before.1.get(at).cloned().unwrap_or(Value::Unknown),
                    iota,
                    place: file.place(name),
                });
            }
        }
    }

    pub(super) fn values(&self, ty: &str, base: &Values) -> Definition {
        let checked = self.checked(ty, None, base);
        if let Some(Ok(reading)) = &checked
            && reading.unread.is_none()
        {
            return Definition::Given(Ok(reading.clone()));
        }
        let own = |constant: &&Constant| constant.name != "_" && self.type_of(constant) == Some(ty);
        let constants: Vec<_> = self.constants.iter().filter(own).collect();
        let is_flag = |constant: &&Constant| matches!(constant.value, Value::Shift);
        if constants.is_empty() || constants.iter().any(is_flag) {
            return checked.map_or_else(|| Definition::Free(base.clone()), Definition::Given);
        }
        let mut all = BTreeSet::new();
        for constant in constants {
            let refuse = |what: &str| {
                Definition::Given(Err(Unreadable {
                    what: what.to_owned(),
                    place: constant.place.clone(),
                }))
            };
            let Some(value) = self.literal(&constant.value, constant.iota, 0) else {
                return refuse("cannot read this constant");
            };
            // `StatusCount` at the end of a list is no status.
            let name = &constant.name;
            let is_end = |end: &str| {
                let before = name.len().checked_sub(end.len());
                let (before, last) = before
                    .and_then(|at| name.split_at_checked(at))
                    .unwrap_or(("", ""));
                // `Weekend` has no such word.
                last.eq_ignore_ascii_case(end)
                    && (before.is_empty()
                        || before.ends_with('_')
                        || last.starts_with(char::is_uppercase))
            };
            let start = name.get(..3).unwrap_or_default().to_lowercase();
            let is_count = ["count", "max", "end", "limit", "sentinel"]
                .into_iter()
                .any(is_end)
                || ["num", "max"].contains(&start.as_str());
            if is_count && matches!(value, Literal::Number(_)) {
                return refuse("cannot tell if this constant is a value or a limit");
            }
            all.insert(value);
        }
        match values_of(&all) {
            Some(values) => Definition::Constants(values),
            None => Definition::Free(base.clone()),
        }
    }

    fn type_of<'b>(&'b self, constant: &'b Constant) -> Option<&'b str> {
        match (&constant.ty, &constant.value) {
            (Some(ty), _) | (None, Value::Made(ty, _)) => Some(ty),
            _ => None,
        }
    }

    /// The value of an expression in a function.
    pub fn constant(&self, file: File<'_>, node: Node<'_>) -> Option<Literal> {
        self.literal(&value_of(file, node), 0, 0)
    }

    fn literal(&self, value: &Value, iota: i128, depth: u8) -> Option<Literal> {
        // Go refuses constants that use each other, but the linter also gets code with mistakes.
        if depth > 20 {
            return None;
        }
        match value {
            Value::Literal(literal) => Some(literal.clone()),
            Value::Iota => Some(Literal::Number(iota)),
            Value::Name(name) => {
                let mut found = self.constants.iter().filter(|one| one.name == *name);
                let found = found.next()?;
                self.literal(&found.value, found.iota, depth + 1)
            }
            Value::Made(_, inner) => self.literal(inner, iota, depth + 1),
            Value::Binary(op, left, right) => {
                let left = self.literal(left, iota, depth + 1)?;
                match (left, self.literal(right, iota, depth + 1)?) {
                    (Literal::Number(a), Literal::Number(b)) => Some(Literal::Number(match op {
                        '+' => a.checked_add(b)?,
                        '-' => a.checked_sub(b)?,
                        '*' => a.checked_mul(b)?,
                        _ => return None,
                    })),
                    (Literal::Text(a), Literal::Text(b)) if *op == '+' => {
                        Some(Literal::Text(a + &b))
                    }
                    _ => None,
                }
            }
            Value::Shift | Value::Unknown => None,
        }
    }
}
pub fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node);
    let inner = |name: &str| {
        let node = node.child_by_field_name(name);
        Box::new(node.map_or(Value::Unknown, |node| value_of(file, node)))
    };
    match node.kind() {
        "interpreted_string_literal" => unescaped(text.trim_matches('"'))
            .map_or(Value::Unknown, |text| Value::Literal(Literal::Text(text))),
        "raw_string_literal" => Value::Literal(Literal::Text(text.trim_matches('`').to_owned())),
        "int_literal" => {
            let number = whole_number(text).map(Literal::Number);
            number.map_or(Value::Unknown, Value::Literal)
        }
        "iota" => Value::Iota,
        "identifier" if text == "iota" => Value::Iota,
        "identifier" => Value::Name(text.to_owned()),
        "parenthesized_expression" => children(node)
            .first()
            .map_or(Value::Unknown, |node| value_of(file, *node)),
        "unary_expression" if text.starts_with('-') => Value::Binary(
            '-',
            Box::new(Value::Literal(Literal::Number(0))),
            inner("operand"),
        ),
        "binary_expression" => {
            let op = node.child_by_field_name("operator");
            match op.map(|op| file.text(op)) {
                Some("<<") => Value::Shift,
                Some(op @ ("+" | "-" | "*")) => Value::Binary(
                    op.chars().next().unwrap_or_default(),
                    inner("left"),
                    inner("right"),
                ),
                _ => Value::Unknown,
            }
        }
        "call_expression" | "type_conversion_expression" => {
            let name = node
                .child_by_field_name("function")
                .or_else(|| node.child_by_field_name("type"));
            let argument = match node.child_by_field_name("arguments") {
                Some(arguments) => children(arguments).first().copied(),
                None => node.child_by_field_name("operand"),
            };
            match name.zip(argument) {
                Some((name, argument)) => Value::Made(
                    file.text(name).to_owned(),
                    Box::new(value_of(file, argument)),
                ),
                None => Value::Unknown,
            }
        }
        _ => Value::Unknown,
    }
}
