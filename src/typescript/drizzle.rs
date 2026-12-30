//! Read the tables of Drizzle.

use std::collections::BTreeMap;

use tree_sitter::Node;

use crate::code::{File, children};
use crate::rust::{Column, Holds};
use crate::stored::{Basic, Native};
use crate::typescript::shape::{Shape, listed_shape, numbers, shape_of, texts};
use crate::typescript::value::{key, string, value_of};
use crate::typescript::{Row, part};
use crate::values::amount::Amounts;

/// `pgTable('orders', { status: text('status', { enum: ['new'] }) })`
pub(super) fn drizzle_table(file: File<'_>, name: Node<'_>, value: Node<'_>) -> Option<Row> {
    let function = part(value, "function")?;
    if !["pgTable", "mysqlTable", "sqliteTable"].contains(&file.text(function)) {
        return None;
    }
    let arguments = children(part(value, "arguments")?);
    let table = string(file, *arguments.first()?)?;
    let object = arguments.get(1).filter(|node| node.kind() == "object")?;
    let owner = file.text(name);
    let columns = children(*object).into_iter().filter_map(|pair| {
        let (own, value) = (part(pair, "key")?, part(pair, "value")?);
        let (explicit, shape) = drizzle_column(file, value);
        let name = key(file, own);
        let column = Column {
            field: format!("{owner}.{name}"),
            is_explicit: explicit.is_some(),
            name: explicit.unwrap_or(name),
            place: file.place(own),
            holds: Holds::Plain,
            native: drizzle_native(file, function, value),
        };
        Some((column, shape))
    });
    Some(Row {
        name: owner.to_owned(),
        place: file.place(name),
        table: Some(table),
        columns: columns.collect(),
        checks: BTreeMap::new(),
        bases: Vec::new(),
        covers: Vec::new(),
    })
}

/// Drizzle has these for columns whose values the linter does not compare.
const BUILDERS: &[&str] = &[
    "text",
    "varchar",
    "char",
    "integer",
    "int",
    "bigint",
    "timestamp",
    "datetime",
    "date",
    "time",
    "json",
    "jsonb",
    "uuid",
    "real",
    "numeric",
    "decimal",
    "float",
    "double",
    "doublePrecision",
    "blob",
    "mysqlEnum",
];

/// Drizzle columns can be null without `notNull()`.
fn drizzle_native(file: File<'_>, table: Node<'_>, node: Node<'_>) -> Native {
    let text: String = file.text(node).split_whitespace().collect();
    let name = text.split(['(', '.']).next().unwrap_or_default();
    let whole = |bits: u32| {
        let half = 1_i128 << (bits - 1);
        Some(Basic::Whole(Amounts::new([(-half, half - 1)])))
    };
    let (is_mysql, is_unsigned) = (
        file.text(table) == "mysqlTable",
        text.contains("unsigned:true"),
    );
    let basic = match name {
        "text" | "varchar" | "char" if !text.contains("mode:") => Some(Basic::Text),
        "boolean" => Some(Basic::Bool),
        _ if is_unsigned || text.contains("mode:") => None,
        "integer" | "int" | "serial" if !is_mysql || name == "int" => whole(32),
        "smallint" | "smallserial" => whole(16),
        "tinyint" => whole(8),
        "mediumint" => whole(24),
        "bigint" | "bigserial" => whole(64),
        _ => None,
    };
    // A function of the project can choose the name of the column itself.
    let is_known = basic.is_some() || BUILDERS.contains(&name);
    let is_filled = ["notNull()", "primaryKey(", "serial("]
        .iter()
        .any(|part| text.contains(part));
    Native {
        longest: None,
        is_written: false,
        takes_null: is_known.then_some(!is_filled),
        basic,
        is_column: is_known,
    }
}

/// The name of a column and its type.
fn drizzle_column(file: File<'_>, node: Node<'_>) -> (Option<String>, Shape) {
    let mut call = node;
    let mut chosen = None;
    // `text('status').$type<Status>().notNull()`
    while let Some(function) = part(call, "function") {
        let Some(object) = part(function, "object").filter(|one| one.kind() == "call_expression")
        else {
            break;
        };
        if part(function, "property").is_some_and(|one| file.text(one) == "$type") {
            let ty = part(call, "type_arguments").map(children);
            chosen = ty.and_then(|ty| Some(shape_of(file, *ty.first()?)));
        }
        call = object;
    }
    let name = part(call, "function").map_or("", |function| file.text(function));
    let arguments = part(call, "arguments").map(children).unwrap_or_default();
    let explicit = arguments.first().and_then(|first| string(file, *first));
    let options = arguments.iter().filter(|node| node.kind() == "object");
    let mut pairs = options.flat_map(|node| children(*node));
    let listed = pairs.find(|pair| part(*pair, "key").is_some_and(|own| key(file, own) == "enum"));
    let shape = if let Some(shape) = chosen {
        shape
    } else if let Some(value) = listed.and_then(|pair| part(pair, "value")) {
        listed_shape(value_of(file, value))
    } else if name == "mysqlEnum" {
        let list = arguments.iter().find(|node| node.kind() != "string");
        list.map_or(Shape::Unknown, |list| listed_shape(value_of(file, *list)))
    } else {
        match name {
            "text" | "varchar" | "char" => Shape::Plain(texts()),
            "integer" | "int" | "smallint" | "bigint" | "serial" | "bigserial" | "tinyint"
            | "mediumint" => Shape::Plain(numbers()),
            "boolean" => Shape::Bool,
            // `statusEnum('status')`
            _ if !name.is_empty() && name.chars().all(char::is_alphanumeric) => {
                Shape::Inferred(name.to_owned())
            }
            _ => Shape::Unknown,
        }
    };
    (explicit, shape)
}
