//! An SQL type or a column, and the type of its values.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    ArrayElemTypeDef, CharacterLength, DataType, Expr, Spanned as _, visit_expressions_mut,
};

use crate::Values;
use crate::report::{Place, Unreadable};
use crate::sql::database::{Collation, Database};
use crate::sql::{File, key};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

/// An SQL type or a column.
#[derive(Debug, Clone)]
pub struct Item {
    pub place: Place,
    /// How the rules call the value: `value` in a type, or the name of the column.
    pub(super) value: String,
    /// A type (`CREATE DOMAIN` or `CREATE TYPE ... AS ENUM`), not a column.
    pub is_type: bool,
    /// The type of the values. For a list, the type of its elements.
    pub(super) data_type: ValueType,
    pub(super) database: Database,
    pub collation: Collation,
    pub is_array: bool,
    /// A foreign key repeats a value of another column.
    pub is_reference: bool,
    pub checks: Vec<(Expr, Place)>,
    /// PostgreSQL does not compare it with the rules until a row uses it.
    pub default: Option<(Expr, Place)>,
    /// A migration that could not be followed can have changed it.
    pub doubt: Option<Unreadable>,
    /// A later statement gives it another type, so only its values are not certain. With that type,
    /// and whether it is a list.
    pub retyped: Option<(Unreadable, ValueType, bool)>,
    /// Whether the column can be NULL, if that is known.
    pub takes_null: Option<bool>,
    /// The database can give a new row a value, such as the next number.
    pub is_filled: bool,
    /// Only the database gives the value.
    pub is_computed: bool,
    /// The migration that changed the type.
    pub resized: Option<Place>,
}

impl Item {
    /// An enum.
    pub fn listed(place: Place, words: impl IntoIterator<Item = String>) -> Self {
        Self {
            place,
            value: "value".to_owned(),
            is_type: true,
            data_type: ValueType::Known(Values::Text(Rule::listed(words))),
            database: Database::Postgres,
            collation: Collation::default(),
            is_array: false,
            is_reference: false,
            checks: Vec::new(),
            default: None,
            doubt: None,
            retyped: None,
            takes_null: None,
            is_filled: false,
            is_computed: false,
            resized: None,
        }
    }

    /// `enum('a', 'b')` in MySQL.
    pub fn is_list(&self) -> bool {
        matches!(&self.data_type, ValueType::Known(Values::Text(rule)) if rule.is_list())
    }

    pub fn has_rule(&self) -> bool {
        !self.checks.is_empty() || self.is_list()
    }

    /// An enum always stores its own spelling, so there everything counts.
    pub fn compare_with(&mut self, collation: Collation) {
        if !self.is_list() {
            self.collation = collation;
        }
    }

    /// A column, or a domain if there is no name. Each expression comes with its file.
    pub fn new(
        database: Database,
        place: Place,
        column: Option<&str>,
        data_type: &DataType,
        checks: Vec<(Expr, Arc<Path>)>,
        default: Option<(Expr, Arc<Path>)>,
    ) -> Self {
        let (data_type, is_array) = database.value_type(data_type);
        let located = |(expr, path): (Expr, Arc<Path>)| located(&File { path: &path }, &expr);
        Self {
            place,
            value: column.unwrap_or("value").to_owned(),
            is_type: column.is_none(),
            data_type,
            database,
            collation: Collation::default(),
            is_array,
            is_reference: false,
            checks: checks.into_iter().map(located).collect(),
            default: default.map(located),
            doubt: None,
            retyped: None,
            takes_null: None,
            is_filled: false,
            is_computed: false,
            resized: None,
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum ValueType {
    /// A built-in type, or an enum with its values.
    Known(Values),
    /// Another type by name. Types of extensions are not in the files.
    Named(String),
    /// A text that PostgreSQL compares in its own way, and why.
    OddText(&'static str),
    Other,
}

/// The rule and its place. A rule can only use its own table, so `orders.status` is `status`.
pub(super) fn located(file: &File<'_>, expr: &Expr) -> (Expr, Place) {
    let mut short = expr.clone();
    let _ = visit_expressions_mut(&mut short, |expr| {
        if let Expr::CompoundIdentifier(parts) = expr
            && let Some(last) = parts.pop()
        {
            *expr = Expr::Identifier(last);
        }
        ControlFlow::<()>::Continue(())
    });
    (short, file.place(expr.span()))
}

/// The type of the values, and whether there is a list of them.
pub fn postgres_type(data_type: &DataType) -> (ValueType, bool) {
    let number = |from: i64, to: i64| {
        let range = (i128::from(from), i128::from(to));
        ValueType::Known(Values::Number(Amounts::new([range])))
    };
    let value = match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => {
            return (postgres_type(element).0, true);
        }
        DataType::Text => ValueType::Known(Values::Text(Rule::any())),
        DataType::Varchar(length)
        | DataType::CharVarying(length)
        | DataType::CharacterVarying(length) => ValueType::Known(Values::Text(match length {
            Some(CharacterLength::IntegerLength { length, .. }) => {
                Rule::length(0, usize::try_from(*length).ok())
            }
            _ => Rule::any(),
        })),
        DataType::SmallInt(_) | DataType::Int2(_) => number(i16::MIN.into(), i16::MAX.into()),
        DataType::Int(_) | DataType::Integer(_) | DataType::Int4(_) => {
            number(i32::MIN.into(), i32::MAX.into())
        }
        DataType::BigInt(_) | DataType::Int8(_) => number(i64::MIN, i64::MAX),
        DataType::Bytea => ValueType::Known(Values::Bytes(Bytes::any())),
        DataType::Char(_) | DataType::Character(_) => {
            ValueType::OddText("char(n) ignores spaces at the end, use text or varchar")
        }
        DataType::Custom(name, _) => match key(name).as_str() {
            "bpchar" => ValueType::OddText("bpchar ignores spaces at the end, use text or varchar"),
            "citext" => ValueType::OddText("citext ignores capitals, Rust does not"),
            "name" => ValueType::OddText("PostgreSQL cuts a long name instead of refusing it"),
            name => ValueType::Named(name.to_owned()),
        },
        _ => ValueType::Other,
    };
    (value, false)
}
