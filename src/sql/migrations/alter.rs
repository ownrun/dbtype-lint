//! Change tables, columns, enums and domains.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, AlterTypeOperation, ColumnOption, Expr, Ident,
    ObjectName, RenameTableNameKind, TableConstraint, Value, visit_expressions_mut,
};

use crate::sql::database::{Database, is_computed};
use crate::sql::migrations::rules::{drop_rule, rename_rule};
use crate::sql::migrations::table::{
    Body, Failure, NOT_CREATED, Table, Type, column_rule, default_of, plain_type, type_name,
};
use crate::sql::migrations::{Migrations, beside, find, known, last, lower, object};
use crate::sql::{key, place};

impl Migrations {
    pub(super) fn alter_type(
        &mut self,
        name: &str,
        operation: AlterTypeOperation,
    ) -> Result<(), Failure> {
        let found = find(&self.types, name).ok_or_else(|| Failure::from(NOT_CREATED))?;
        if let AlterTypeOperation::Rename(rename) = &operation {
            return self.rename_type(&found, &lower(&rename.new_name));
        }
        let Some(Type {
            body: Body::Enum(words),
            ..
        }) = self.types.get_mut(&found)
        else {
            return Err("it is no enum".into());
        };
        match operation {
            AlterTypeOperation::AddValue(add) => {
                if !words.contains(&add.value.value) {
                    words.push(add.value.value);
                }
            }
            AlterTypeOperation::RenameValue(rename) => {
                let (from, to) = (rename.from.value, rename.to.value);
                let word = words.iter_mut().find(|word| **word == from);
                word.ok_or_else(|| Failure::from("it does not have this value"))?
                    .clone_from(&to);
                self.rename_default(&found, &from, &to);
            }
            AlterTypeOperation::Rename(_) => {}
        }
        Ok(())
    }

    /// PostgreSQL keeps the value of a default, not its text.
    fn rename_default(&mut self, ty: &str, from: &str, to: &str) {
        let types = self.types.clone();
        let columns = self
            .tables
            .values_mut()
            .flat_map(|table| &mut table.columns);
        columns.for_each(|column| {
            let name = type_name(&mut column.data_type).map(|name| key(name));
            let is_it = name.and_then(|name| find(&types, &name)).as_deref() == Some(ty);
            let Some((value, _)) = column.default.as_mut().filter(|_| is_it) else {
                return;
            };
            let _ = visit_expressions_mut(value, |expr| {
                if let Expr::Value(value) = expr
                    && let Value::SingleQuotedString(text) = &mut value.value
                    && text == from
                {
                    to.clone_into(text);
                }
                ControlFlow::<()>::Continue(())
            });
        });
    }

    fn rename_type(&mut self, found: &str, name: &str) -> Result<(), Failure> {
        let new = beside(found, name);
        if self.types.contains_key(&new) {
            return Err(Failure::Exists);
        }
        let all = self.types.clone();
        let is_it = |name: &ObjectName| find(&all, &key(name)).as_deref() == Some(found);
        let columns = self
            .tables
            .values_mut()
            .flat_map(|table| &mut table.columns);
        let bases = self.types.values_mut().filter_map(|ty| match &mut ty.body {
            Body::Domain(base, _) => Some(&mut **base),
            Body::Enum(_) => None,
        });
        columns
            .map(|column| &mut column.data_type)
            .chain(bases)
            .filter_map(type_name)
            .filter(|name| is_it(name))
            .for_each(|name| *name = object(&new));
        if let Some(ty) = self.types.remove(found) {
            self.types.insert(new, ty);
        }
        Ok(())
    }

    /// The result is the name after the change.
    pub(super) fn alter_domain(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        operation: &AlterTableOperation,
    ) -> Result<String, Failure> {
        let found = find(&self.types, name).ok_or_else(|| Failure::from(NOT_CREATED))?;
        if let AlterTableOperation::RenameTable { table_name } = operation {
            let (RenameTableNameKind::As(new) | RenameTableNameKind::To(new)) = table_name;
            let new = known(new);
            self.rename_type(&found, last(&new))?;
            return Ok(beside(&found, last(&new)));
        }
        let added = match operation {
            AlterTableOperation::AddConstraint { constraint, .. } => {
                Some(self.named(&found, &[], constraint, None, path))
            }
            _ => None,
        };
        let ty = self.types.get_mut(&found);
        let Type {
            constraints: rules,
            body,
            ..
        } = ty.ok_or_else(|| Failure::from(NOT_CREATED))?;
        match operation {
            AlterTableOperation::AlterColumn { op, .. } => {
                let Body::Domain(_, default) = body else {
                    return Err("it is no domain".into());
                };
                match op {
                    AlterColumnOperation::SetDefault { value } => {
                        *default = Some(Box::new(value.clone()));
                    }
                    AlterColumnOperation::DropDefault => *default = None,
                    _ => {}
                }
            }
            AlterTableOperation::AddConstraint { .. } => rules.extend(added),
            AlterTableOperation::DropConstraint {
                name, if_exists, ..
            } => drop_rule(rules, &lower(name), *if_exists)?,
            AlterTableOperation::RenameConstraint { old_name, new_name } => {
                rename_rule(rules, old_name, new_name);
            }
            _ => {}
        }
        Ok(found)
    }

    /// The result is the name after the change.
    pub(super) fn alter_table(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        operation: &AlterTableOperation,
        if_exists: bool,
    ) -> Result<String, Failure> {
        use AlterTableOperation as Op;
        let is_change = matches!(
            operation,
            Op::AddConstraint { .. }
                | Op::AddColumn { .. }
                | Op::DropColumn { .. }
                | Op::DropConstraint { .. }
                | Op::RenameColumn { .. }
                | Op::RenameTable { .. }
                | Op::RenameConstraint { .. }
                | Op::AlterColumn { .. }
                | Op::ModifyColumn { .. }
                | Op::ChangeColumn { .. }
                | Op::DropForeignKey { .. }
        );
        if !is_change || self.ignored.contains(name) {
            return Ok(name.to_owned());
        }
        let Some(name) = find(&self.tables, name) else {
            let is_similar = self.tables.keys().any(|key| last(key) == last(name));
            return if if_exists && !is_similar {
                Ok(name.to_owned())
            } else {
                Err(NOT_CREATED.into())
            };
        };
        let database = self.database;
        let table = self.table(&name)?;
        let has_column =
            |table: &Table, column: &str| table.columns.iter().any(|c| c.name == column);
        match operation {
            Op::AddConstraint { constraint, .. } => {
                self.constrain(path, &name, constraint, None)?
            }
            Op::AddColumn {
                if_not_exists,
                column_def,
                ..
            } => {
                if !has_column(table, &lower(&column_def.name)) {
                    self.add_column(path, &name, column_def)?;
                } else if !if_not_exists {
                    return Err(Failure::Exists);
                }
            }
            Op::DropColumn {
                column_names,
                if_exists,
                ..
            } => column_names.iter().map(lower).try_for_each(|column| {
                if !has_column(table, &column) && !if_exists && !table.has_others {
                    return Err(Failure::from("no earlier migration creates the column"));
                }
                table.columns.retain(|c| c.name != column);
                table.constraints.retain(|rule| !rule.mentions(&column));
                Ok(())
            })?,
            Op::DropConstraint {
                name, if_exists, ..
            } => drop_rule(&mut table.constraints, &lower(name), *if_exists)?,
            Op::DropForeignKey { name, .. } => {
                table.constraints.retain(|rule| rule.name != lower(name));
            }
            Op::RenameConstraint { old_name, new_name } => {
                rename_rule(&mut table.constraints, old_name, new_name);
            }
            // A column that a query made is not known.
            Op::RenameColumn {
                old_column_name: column,
                ..
            }
            | Op::AlterColumn {
                column_name: column,
                ..
            }
            | Op::ModifyColumn {
                col_name: column, ..
            }
            | Op::ChangeColumn {
                old_name: column, ..
            } if table.has_others && !has_column(table, &lower(column)) => {}
            Op::RenameColumn {
                old_column_name,
                new_column_name,
            } => {
                table.rename_column(path, old_column_name, new_column_name)?;
            }
            Op::ModifyColumn {
                col_name: old,
                data_type,
                options,
                ..
            }
            | Op::ChangeColumn {
                old_name: old,
                data_type,
                options,
                ..
            } => {
                let new = match operation {
                    Op::ChangeColumn { new_name, .. } => new_name,
                    _ => old,
                };
                if lower(new) != lower(old) {
                    table.rename_column(path, old, new)?;
                }
                let collation = table.collation.clone();
                let column = table.column(new)?;
                column.place = place(path, new.span);
                column.data_type = plain_type(data_type);
                column.default = default_of(path, options.iter());
                let takes_null = Database::takes_null(data_type, options.iter());
                column.takes_null = if column.is_key {
                    Some(false)
                } else {
                    takes_null
                };
                column.is_computed = is_computed(options.iter());
                column.is_filled =
                    database.fills(data_type, options.iter()) && column.default.is_none();
                column.collation = database.collation(options.iter(), collation.as_deref());
                column.doubt = None;
                let own = Ident::new(column_rule(&lower(new)));
                table.constraints.retain(|rule| rule.name != own.value);
                let own = (database == Database::Mariadb).then_some(&own);
                options.iter().try_for_each(|option| match option {
                    ColumnOption::Check(check) => {
                        let rule = TableConstraint::Check(check.clone());
                        self.constrain(path, &name, &rule, own)
                    }
                    _ => Ok(()),
                })?;
            }
            Op::AlterColumn { column_name, op } => {
                let column = table.column(column_name)?;
                match op {
                    AlterColumnOperation::SetDefault { value } => {
                        column.default = Some((value.clone(), Arc::clone(path)));
                    }
                    AlterColumnOperation::DropDefault => column.default = None,
                    AlterColumnOperation::SetNotNull => column.takes_null = Some(false),
                    AlterColumnOperation::DropNotNull => column.takes_null = Some(true),
                    AlterColumnOperation::SetDataType { data_type, .. } => {
                        column.data_type = plain_type(data_type);
                    }
                    AlterColumnOperation::AddGenerated { .. } => column.is_filled = true,
                    AlterColumnOperation::GenericOptions { .. } => {}
                }
            }
            Op::RenameTable { table_name } => {
                let (RenameTableNameKind::As(new) | RenameTableNameKind::To(new)) = table_name;
                let new = beside(&name, last(&known(new)));
                if self.tables.contains_key(&new) {
                    return Err(Failure::Exists);
                }
                if let Some(mut table) = self.tables.remove(&name) {
                    if database.is_mysql() {
                        // The names that MySQL made follow the table.
                        let start = |table: &str| format!("{}_chk_", last(table));
                        table.constraints.iter_mut().for_each(|rule| {
                            if let Some(rest) = rule.name.strip_prefix(&start(&name)) {
                                rule.name = format!("{}{rest}", start(&new));
                            }
                        });
                    }
                    self.tables.insert(new.clone(), table);
                }
                let rules = self.tables.values_mut().flat_map(|t| &mut t.constraints);
                rules.for_each(|rule| match &mut rule.rule {
                    TableConstraint::ForeignKey(key) if known(&key.foreign_table) == name => {
                        key.foreign_table = object(&new);
                    }
                    _ => {}
                });
                return Ok(new);
            }
            _ => {}
        }
        Ok(name)
    }
}
