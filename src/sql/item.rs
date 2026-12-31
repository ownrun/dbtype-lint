//! An SQL type or a column, and the type of its values.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{DataType, Expr, Spanned as _, visit_expressions_mut};

use crate::Values;
use crate::report::{Place, Unreadable};
use crate::sql::database::{Collation, Database};
use crate::sql::place;
use crate::values::rule::Rule;

/// An SQL type or a column.
#[derive(Debug)]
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
    /// A later statement gives it another type, so only its values are not certain.
    pub retyped: Option<Unreadable>,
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
            data_type: ValueType::Known(Values::Text(Rule::listed(words))),
            ..Self::new(
                Database::Postgres,
                place,
                None,
                &DataType::Text,
                Vec::new(),
                None,
            )
        }
    }

    /// `enum('a', 'b')` in MySQL.
    pub fn is_list(&self) -> bool {
        matches!(&self.data_type, ValueType::Known(Values::Text(rule)) if rule.is_list())
    }

    pub fn has_rule(&self) -> bool {
        !self.checks.is_empty() || self.is_list()
    }

    /// What a column says about its values, without the places.
    pub(super) fn shown(&self) -> String {
        let mut rules: Vec<_> = self
            .checks
            .iter()
            .map(|(rule, _)| rule.to_string())
            .collect();
        rules.sort();
        let default = self.default.as_ref().map(|(value, _)| value.to_string());
        let null = self.takes_null;
        let (ty, collation) = (&self.data_type, self.stored());
        format!(
            "{ty:?} {} {collation:?} {null:?} {default:?} {rules:?}",
            self.is_array
        )
    }

    /// How the stored values compare. An enum always stores its own spelling, so there everything
    /// counts.
    pub fn stored(&self) -> Collation {
        match self.is_list() {
            true => Collation::default(),
            false => self.collation,
        }
    }

    /// A column, or a domain if there is no name. Each expression comes with its file.
    pub fn new(
        database: Database,
        place: Place,
        column: Option<&str>,
        data_type: &DataType,
        mut checks: Vec<(Expr, Arc<Path>)>,
        default: Option<(Expr, Arc<Path>)>,
    ) -> Self {
        // MariaDB keeps a `json` column like this, and writes it so into a dump.
        let is_long = database == Database::Mariadb && *data_type == DataType::LongText;
        let json = column.filter(|_| is_long).and_then(|column| {
            let wanted = format!("json_valid({})", column.to_lowercase());
            let mut rules = checks.iter();
            rules.position(|(rule, _)| rule.to_string().to_lowercase().replace('`', "") == wanted)
        });
        let data_type = match json {
            Some(at) => {
                checks.remove(at);
                &DataType::JSON
            }
            None => data_type,
        };
        let (data_type, is_array) = database.value_type(data_type);
        let located = |(expr, path): (Expr, Arc<Path>)| located(&path, &expr);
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

#[derive(Debug, PartialEq)]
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
pub(super) fn located(path: &Arc<Path>, expr: &Expr) -> (Expr, Place) {
    let mut short = expr.clone();
    let _ = visit_expressions_mut(&mut short, |expr| {
        if let Expr::CompoundIdentifier(parts) = expr
            && let Some(last) = parts.pop()
        {
            *expr = Expr::Identifier(last);
        }
        ControlFlow::<()>::Continue(())
    });
    (short, place(path, expr.span()))
}
