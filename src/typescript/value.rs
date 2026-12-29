//! Read a value as it is written.

use tree_sitter::Node;

use crate::code::{File, Literal, children, unescaped, whole_number};
use crate::typescript::{Members, part};

/// A value, before the other files are read.
#[derive(Debug, Clone)]
pub enum Value {
    Literal(Literal),
    List(Vec<Value>),
    Object(Members),
    Name(String),
    /// `Status.New`
    Member(String, String),
    /// `...X`
    Spread(Box<Value>),
    /// `z.enum(X)` and others that list the values of X.
    Schema(Box<Value>),
    Unknown,
}

/// A key of an object, or the name of a field.
pub(super) fn key(file: File<'_>, node: Node<'_>) -> String {
    file.text(node).trim_matches(['"', '\'']).to_owned()
}

pub(super) fn string(file: File<'_>, node: Node<'_>) -> Option<String> {
    match value_of(file, node) {
        Value::Literal(Literal::Text(text)) => Some(text),
        _ => None,
    }
}

pub fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node);
    let first = || {
        let first = children(node).first().copied();
        first.map_or(Value::Unknown, |node| value_of(file, node))
    };
    let known = |literal: Option<Literal>| literal.map_or(Value::Unknown, Value::Literal);
    match node.kind() {
        "string" => {
            let inner = text.get(1..text.len() - 1).unwrap_or_default();
            known(unescaped(inner).map(Literal::Text))
        }
        "template_string" if children(node).iter().all(|n| n.kind() == "string_fragment") => {
            known(unescaped(text.trim_matches('`')).map(Literal::Text))
        }
        "number" => known(whole_number(text).map(Literal::Number)),
        "unary_expression" => {
            let number = text
                .strip_prefix('-')
                .and_then(|text| whole_number(text.trim()));
            known(number.map(|number| Literal::Number(-number)))
        }
        "identifier" => Value::Name(text.to_owned()),
        "parenthesized_expression" | "as_expression" | "satisfies_expression" => first(),
        "array" => {
            let items = children(node).into_iter();
            Value::List(items.map(|item| value_of(file, item)).collect())
        }
        "spread_element" => Value::Spread(Box::new(first())),
        "object" => {
            let pairs = children(node).into_iter().map(|pair| {
                let (own, value) = (part(pair, "key")?, part(pair, "value")?);
                let is_plain = own.kind() != "computed_property_name";
                is_plain.then(|| (key(file, own), value_of(file, value)))
            });
            pairs
                .collect::<Option<Vec<_>>>()
                .map_or(Value::Unknown, Value::Object)
        }
        "member_expression" => match text.split('.').collect::<Vec<_>>()[..] {
            [name, member] => Value::Member(name.to_owned(), member.to_owned()),
            _ => Value::Unknown,
        },
        "new_expression" => {
            let is_set = part(node, "constructor").is_some_and(|name| file.text(name) == "Set");
            let list = part(node, "arguments").map(children).unwrap_or_default();
            let first = list.first().filter(|_| is_set);
            first.map_or(Value::Unknown, |first| value_of(file, *first))
        }
        "call_expression" => called(file, node),
        _ => Value::Unknown,
    }
}

/// Calls that keep or list values.
fn called(file: File<'_>, node: Node<'_>) -> Value {
    let Some(function) = part(node, "function") else {
        return Value::Unknown;
    };
    let arguments = part(node, "arguments").map(children).unwrap_or_default();
    let argument = |at: usize| {
        let node = arguments.get(at);
        node.map_or(Value::Unknown, |node| value_of(file, *node))
    };
    let name = file.text(function);
    let last = name.rsplit('.').next().unwrap_or_default();
    match name {
        "z.enum" | "zod.enum" | "z.nativeEnum" | "v.picklist" | "v.enum" => {
            return Value::Schema(Box::new(argument(0)));
        }
        "z.literal" => return Value::Schema(Box::new(Value::List(vec![argument(0)]))),
        "pgEnum" => return Value::Schema(Box::new(argument(1))),
        "Object.freeze" | "Object.values" => return argument(0),
        _ if last == "enum" && name.contains("Schema(") => {
            return Value::Schema(Box::new(argument(1)));
        }
        _ => {}
    }
    // `z.enum([...]).default('new')`
    let keeps = [
        "optional", "nullable", "nullish", "default", "describe", "catch",
    ];
    match part(function, "object") {
        Some(object) if keeps.contains(&last) && object.kind() == "call_expression" => {
            called(file, object)
        }
        _ => Value::Unknown,
    }
}
