//! The tables and types as the migrations so far leave them.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterColumnOperation, ArrayElemTypeDef, ColumnOption, DataType, Expr, Ident, ObjectName,
    TableConstraint, visit_expressions_mut,
};

use crate::report::{Place, Unreadable};
use crate::sql::database::Collation;
use crate::sql::migrations::{is_in, known, lower, object};
use crate::sql::place;

#[derive(Debug, Clone)]
pub(super) struct Column {
    pub(super) name: String,
    pub(super) place: Place,
    pub(super) data_type: DataType,
    pub(super) default: Option<(Expr, Arc<Path>)>,
    pub(super) collation: Collation,
    pub(super) doubt: Option<Unreadable>,
    /// Nothing if a script changes it only in some cases.
    pub(super) takes_null: Option<bool>,
    pub(super) is_filled: bool,
    pub(super) is_computed: bool,
    pub(super) resized: Option<Place>,
    /// A part of the primary key, which is never NULL.
    pub(super) is_key: bool,
}

impl Column {
    pub(super) fn is_same(&self, other: &Self) -> bool {
        let default = |column: &Self| column.default.as_ref().map(|(value, _)| value.clone());
        self.data_type == other.data_type
            && default(self) == default(other)
            && self.collation == other.collation
            && self.doubt.is_some() == other.doubt.is_some()
    }

    pub(super) fn alter(&mut self, path: &Arc<Path>, change: &AlterColumnOperation) {
        match change {
            AlterColumnOperation::SetDefault { value } => {
                self.default = Some((value.clone(), Arc::clone(path)));
            }
            AlterColumnOperation::DropDefault => self.default = None,
            AlterColumnOperation::SetNotNull => self.takes_null = Some(false),
            AlterColumnOperation::DropNotNull => self.takes_null = Some(true),
            AlterColumnOperation::SetDataType { data_type, .. } => {
                self.data_type = plain_type(data_type);
            }
            AlterColumnOperation::AddGenerated { .. } => self.is_filled = true,
            AlterColumnOperation::GenericOptions { .. } => {}
        }
    }
}

/// The rule after a column has no name in MariaDB. It goes away with the next change of the column.
pub(super) fn column_rule(column: &str) -> String {
    format!("rule of {column}")
}

#[derive(Debug, Clone)]
pub(super) struct Constraint {
    pub(super) name: String,
    pub(super) rule: TableConstraint,
    pub(super) path: Arc<Path>,
}

impl Constraint {
    pub(super) fn mentions(&self, column: &str) -> bool {
        match &self.rule {
            TableConstraint::Check(check) => is_in(&check.expr, column),
            TableConstraint::ForeignKey(key) => {
                key.columns.iter().any(|found| lower(found) == column)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Table {
    pub(super) place: Place,
    pub(super) columns: Vec<Column>,
    pub(super) constraints: Vec<Constraint>,
    pub(super) collation: Option<String>,
    /// Some columns come from a query or from another table.
    pub(super) has_others: bool,
    /// A change of the table could not be followed.
    pub(super) is_unsure: bool,
    /// The conditions of its partial indexes, by the names of the indexes.
    pub(super) indexes: Vec<(String, Expr, Arc<Path>)>,
}

impl Table {
    /// Whether a partition says nothing that the whole table does not say.
    pub(super) fn repeats(&self, whole: &Self) -> bool {
        let rules = |table: &Self| {
            let rules = table.constraints.iter();
            rules
                .filter_map(|one| match &one.rule {
                    TableConstraint::Check(check) => Some(check.expr.to_string()),
                    _ => None,
                })
                .collect::<BTreeSet<_>>()
        };
        let is_same = |column: &Column| {
            let mut others = whole.columns.iter();
            others.any(|other| {
                other.name == column.name
                    && other.is_same(column)
                    && other.takes_null == column.takes_null
            })
        };
        self.columns.len() == whole.columns.len()
            && self.columns.iter().all(is_same)
            && rules(self) == rules(whole)
            && ![self, whole]
                .iter()
                .any(|table| table.has_others || table.is_unsure)
    }

    pub(super) fn column(&mut self, name: &Ident) -> Result<&mut Column, Failure> {
        let name = lower(name);
        let found = self.columns.iter_mut().find(|column| column.name == name);
        found.ok_or_else(|| Failure::from("no earlier migration creates the column"))
    }

    /// The rules use the new name then.
    pub(super) fn rename_column(
        &mut self,
        path: &Arc<Path>,
        old: &Ident,
        new: &Ident,
    ) -> Result<(), Failure> {
        let column = self.column(old)?;
        column.name = lower(new);
        column.place = place(path, new.span);
        let (from, to) = (column_rule(&lower(old)), column_rule(&lower(new)));
        let own = self.constraints.iter_mut().filter(|rule| rule.name == from);
        own.for_each(|rule| rule.name.clone_from(&to));
        let rename = |ident: &mut Ident| {
            if lower(ident) == lower(old) {
                ident.value.clone_from(&new.value);
            }
        };
        let rename_in = |expr: &mut Expr| {
            let _ = visit_expressions_mut(expr, |expr| {
                match expr {
                    Expr::Identifier(ident) => rename(ident),
                    Expr::CompoundIdentifier(parts) => {
                        parts.last_mut().into_iter().for_each(rename);
                    }
                    _ => {}
                }
                ControlFlow::<()>::Continue(())
            });
        };
        let indexes = self.indexes.iter_mut();
        indexes.for_each(|(_, condition, _)| rename_in(condition));
        let rules = self.constraints.iter_mut();
        rules.for_each(|rule| match &mut rule.rule {
            TableConstraint::Check(check) => rename_in(&mut check.expr),
            TableConstraint::ForeignKey(key) => key.columns.iter_mut().for_each(rename),
            _ => {}
        });
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(super) struct Type {
    pub(super) place: Place,
    pub(super) body: Body,
    /// Only domains have them.
    pub(super) constraints: Vec<Constraint>,
    pub(super) doubt: Option<Unreadable>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Body {
    Enum(Vec<String>),
    Domain(Box<DataType>, Option<Box<Expr>>),
}

/// Why a statement has no result.
pub(super) enum Failure {
    /// What it creates is there already.
    Exists,
    Unclear(String),
}

impl From<&str> for Failure {
    fn from(why: &str) -> Self {
        Self::Unclear(why.to_owned())
    }
}

pub(super) fn default_of<'a>(
    path: &Arc<Path>,
    mut options: impl Iterator<Item = &'a ColumnOption>,
) -> Option<(Expr, Arc<Path>)> {
    options.find_map(|option| match option {
        ColumnOption::Default(value) => Some((value.clone(), Arc::clone(path))),
        _ => None,
    })
}

pub(super) const NOT_CREATED: &str = "no earlier migration creates it";

/// The name of the type, also below a list.
pub(super) fn type_name(data_type: &mut DataType) -> Option<&mut ObjectName> {
    match data_type {
        DataType::Custom(name, _) => Some(name),
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => type_name(element),
        _ => None,
    }
}

pub(super) fn plain_type(data_type: &DataType) -> DataType {
    let mut data_type = data_type.clone();
    if let Some(name) = type_name(&mut data_type) {
        let plain = known(name);
        *name = object(&plain);
        match plain.as_str() {
            "smallserial" | "serial2" => return DataType::SmallInt(None),
            "serial" | "serial4" => return DataType::Integer(None),
            "bigserial" | "serial8" => return DataType::BigInt(None),
            _ => {}
        }
    }
    data_type
}
