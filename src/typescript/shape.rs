//! Read a type as it is written.

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, children, unescaped};
use crate::typescript::part;
use crate::typescript::value::{Value, value_of};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

/// A type, before the other files are read.
#[derive(Debug, Clone)]
pub enum Shape {
    Literal(Literal),
    Union(Vec<Shape>),
    Name(String),
    /// `typeof X`
    TypeOf(String),
    /// `X[number]`
    Elements(Box<Shape>),
    /// `(typeof X)[number]['key']`
    Each(String, String),
    /// `${Scope}:read`, as texts and types
    Template(Vec<Shape>),
    /// `keyof X`
    Keys(Box<Shape>),
    /// `X[keyof X]`
    Members(Box<Shape>),
    /// `z.infer<typeof X>`
    Inferred(String),
    /// `Exclude<X, Y>`, or `Extract<X, Y>` if it keeps those of Y.
    Without(Box<Shape>, Box<Shape>, bool),
    /// `Order['status']`
    Field(String, String),
    /// `null`
    Nothing,
    Plain(Values),
    Bool,
    Unknown,
}

impl Shape {
    /// `Status` in `Status | null`.
    pub(super) fn without_null(&self) -> &Self {
        if let Self::Union(parts) = self {
            let mut others = parts.iter().filter(|part| !matches!(part, Self::Nothing));
            if let (Some(only), None) = (others.next(), others.next()) {
                return only;
            }
        }
        self
    }
}

/// Every text.
pub fn texts() -> Values {
    Values::Text(Rule::any())
}

/// Every whole number, as far as a database can hold it.
pub fn numbers() -> Values {
    Values::Number(Amounts::signed(64))
}

pub(super) fn shape_of(file: File<'_>, node: Node<'_>) -> Shape {
    let text = file.text(node);
    let inner = children(node);
    let first = || {
        let first = inner.first();
        first.map_or(Shape::Unknown, |node| shape_of(file, *node))
    };
    match node.kind() {
        "parenthesized_type" | "readonly_type" => first(),
        "union_type" => {
            let mut parts = Vec::new();
            for node in inner {
                match shape_of(file, node) {
                    Shape::Union(more) => parts.extend(more),
                    one => parts.push(one),
                }
            }
            Shape::Union(parts)
        }
        "literal_type" => match text {
            "null" | "undefined" => Shape::Nothing,
            "true" | "false" => Shape::Bool,
            _ => match inner.first().map(|node| value_of(file, *node)) {
                Some(Value::Literal(literal)) => Shape::Literal(literal),
                _ => Shape::Unknown,
            },
        },
        "template_literal_type" => {
            let parts = inner.into_iter().map(|part| match part.kind() {
                "template_type" => children(part)
                    .first()
                    .map_or(Shape::Unknown, |ty| shape_of(file, *ty)),
                // A text, or an escape such as `\n`.
                _ => unescaped(file.text(part))
                    .map_or(Shape::Unknown, |text| Shape::Literal(Literal::Text(text))),
            });
            Shape::Template(parts.collect())
        }
        "predefined_type" => match text {
            "string" => Shape::Plain(texts()),
            "number" => Shape::Plain(numbers()),
            "boolean" => Shape::Bool,
            _ => Shape::Unknown,
        },
        "type_identifier" => match text {
            "bigint" => Shape::Plain(numbers()),
            "Buffer" | "Uint8Array" => Shape::Plain(Values::Bytes(Bytes::any())),
            _ => Shape::Name(text.to_owned()),
        },
        "nested_type_identifier" => Shape::Name(text.to_owned()),
        // `string & { readonly __brand: 'Slug' }`
        "intersection_type" => {
            let is_brand = |node: &Node<'_>| {
                let name = file.text(*node).to_lowercase();
                node.kind() == "object_type" || name.contains("brand")
            };
            let (brands, others): (Vec<_>, Vec<_>) = inner.into_iter().partition(is_brand);
            match others[..] {
                [only] if !brands.is_empty() => shape_of(file, only),
                _ => Shape::Unknown,
            }
        }
        "type_query" => {
            let name = text.strip_prefix("typeof").unwrap_or(text).trim();
            Shape::TypeOf(name.to_owned())
        }
        "index_type_query" => Shape::Keys(Box::new(first())),
        "lookup_type" => looked_up(file, &inner),
        "generic_type" => generic(file, node),
        _ => Shape::Unknown,
    }
}

/// `X[number]`, `X['key']` or `X[keyof X]`
fn looked_up(file: File<'_>, inner: &[Node<'_>]) -> Shape {
    match inner {
        [of, index] => {
            let of = shape_of(file, *of);
            let index_text = file.text(*index);
            match (&of, shape_of(file, *index)) {
                _ if index_text == "number" => Shape::Elements(Box::new(of)),
                (Shape::Elements(list), Shape::Literal(Literal::Text(key))) => match &**list {
                    Shape::TypeOf(list) => Shape::Each(list.clone(), key),
                    _ => Shape::Unknown,
                },
                (Shape::Name(owner), Shape::Literal(Literal::Text(name))) => {
                    Shape::Field(owner.clone(), name)
                }
                (Shape::TypeOf(one), Shape::Keys(keys)) => match &*keys {
                    Shape::TypeOf(other) if one == other => Shape::Members(Box::new(of)),
                    _ => Shape::Unknown,
                },
                _ => Shape::Unknown,
            }
        }
        _ => Shape::Unknown,
    }
}

/// `Exclude<X, Y>`, `z.infer<typeof X>` and others.
fn generic(file: File<'_>, node: Node<'_>) -> Shape {
    let name = part(node, "name").map_or("", |name| file.text(name));
    let arguments = part(node, "type_arguments").map(children);
    let arguments = arguments.unwrap_or_default();
    let shape = |at: usize| {
        let node = arguments.get(at);
        node.map_or(Shape::Unknown, |node| shape_of(file, *node))
    };
    match name {
        // Kysely: the type of what is read, added and changed.
        "Generated" | "ColumnType" | "GeneratedAlways" | "Readonly" | "NonNullable" => shape(0),
        "Brand" | "Branded" | "Opaque" | "Tagged" => shape(0),
        "Exclude" | "Extract" => {
            Shape::Without(Box::new(shape(0)), Box::new(shape(1)), name == "Extract")
        }
        "z.infer" | "z.output" | "z.TypeOf" | "v.InferOutput" => match shape(0) {
            Shape::TypeOf(name) => Shape::Inferred(name),
            _ => Shape::Unknown,
        },
        _ => Shape::Unknown,
    }
}

/// The type of a list that Drizzle gets.
pub(super) fn listed_shape(value: Value) -> Shape {
    match value {
        Value::List(items) => {
            let items = items.into_iter().map(|item| match item {
                Value::Literal(literal) => Shape::Literal(literal),
                Value::Member(name, member) => Shape::Name(format!("{name}.{member}")),
                _ => Shape::Unknown,
            });
            Shape::Union(items.collect())
        }
        Value::Name(name) => Shape::Elements(Box::new(Shape::TypeOf(name))),
        Value::Member(name, member) => {
            Shape::Elements(Box::new(Shape::TypeOf(format!("{name}.{member}"))))
        }
        _ => Shape::Unknown,
    }
}
