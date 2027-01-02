//! The rules of tables and types, with the names that the databases give them.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{ColumnDef, ColumnOption, Expr, Ident, TableConstraint, visit_expressions};

use crate::sql::database::{Database, is_same_name};
use crate::sql::migrations::table::{Constraint, Failure, column_rule};
use crate::sql::migrations::{Migrations, is_in, last, lower};

impl Migrations {
    /// The rules after a column.
    pub(super) fn own_rules(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        let is_maria = self.database == Database::Mariadb;
        column.options.iter().try_for_each(|option| {
            let rule = match &option.option {
                ColumnOption::Check(check) if is_maria => {
                    let rule = TableConstraint::Check(check.clone());
                    let name = Ident::new(column_rule(&lower(&column.name)));
                    return self.constrain(path, table, &rule, Some(&name));
                }
                ColumnOption::Check(check) => TableConstraint::Check(check.clone()),
                ColumnOption::ForeignKey(key) => {
                    let mut key = key.clone();
                    key.columns = vec![column.name.clone()];
                    TableConstraint::ForeignKey(key)
                }
                _ => return Ok(()),
            };
            self.constrain(path, table, &rule, option.name.as_ref())
        })
    }

    pub(super) fn constrain(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        rule: &TableConstraint,
        name: Option<&Ident>,
    ) -> Result<(), Failure> {
        if let TableConstraint::PrimaryKey(key) = rule {
            let named = key.columns.iter().filter_map(|one| match &one.column.expr {
                Expr::Identifier(name) => Some(lower(name)),
                _ => None,
            });
            let named: Vec<_> = named.collect();
            let columns = self.table(table)?.columns.iter_mut();
            columns
                .filter(|one| named.contains(&one.name))
                .for_each(|one| {
                    one.is_key = true;
                    one.takes_null = Some(false);
                });
        }
        let is_kept = match rule {
            TableConstraint::Check(check) => check.enforced != Some(false),
            TableConstraint::ForeignKey(_) => true,
            _ => false,
        };
        if !is_kept {
            return Ok(());
        }
        let columns: Vec<_> = self
            .table(table)?
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        let rule = self.named(table, &columns, rule, name, path);
        let table = self.table(table)?;
        // A script can have dropped a foreign key before.
        if matches!(rule.rule, TableConstraint::ForeignKey(_)) {
            table.constraints.retain(|other| other.name != rule.name);
        }
        if table
            .constraints
            .iter()
            .any(|other| other.name == rule.name)
        {
            return Err(Failure::Exists);
        }
        table.constraints.push(rule);
        Ok(())
    }

    /// The rule with its name. PostgreSQL makes one, and a later migration can use it.
    /// shortcut: PostgreSQL shortens the parts of a name that it makes to 63 bytes in all. Do it here too
    /// when `DROP CONSTRAINT` does not find such a long name. Until then, its table is in doubt.
    pub(super) fn named(
        &self,
        owner: &str,
        columns: &[String],
        rule: &TableConstraint,
        name: Option<&Ident>,
        path: &Arc<Path>,
    ) -> Constraint {
        let (own, suffix, used) = match rule {
            TableConstraint::Check(check) => {
                let used: Vec<_> = columns
                    .iter()
                    .filter(|column| is_in(&check.expr, column))
                    .cloned()
                    .collect();
                let used = if used.len() == 1 { used } else { Vec::new() };
                (check.name.as_ref(), "check", used)
            }
            TableConstraint::ForeignKey(key) => {
                let used = key.columns.iter().map(lower).collect();
                (key.name.as_ref(), "fkey", used)
            }
            _ => (None, "key", Vec::new()),
        };
        let name = name.or(own).map(lower).unwrap_or_else(|| {
            let schema = |name: &str| name.rsplit_once('.').map(|(schema, _)| schema.to_owned());
            let tables = self.tables.iter().map(|(name, t)| (name, &t.constraints));
            let types = self.types.iter().map(|(name, t)| (name, &t.constraints));
            let taken: BTreeSet<_> = tables
                .chain(types)
                .filter(|(name, _)| schema(name) == schema(owner))
                .flat_map(|(_, rules)| rules.iter().map(|rule| rule.name.as_str()))
                .collect();
            let is_check = suffix == "check";
            let own = || self.tables.get(owner).into_iter();
            let own = || own().flat_map(|table| table.constraints.iter().map(|rule| &rule.name));
            if self.database == Database::Mariadb && is_check {
                // The first number that is free in this table.
                let mut names = (1..).map(|at| format!("constraint_{at}"));
                let free = names.find(|name| !own().any(|own| own == name));
                return free.unwrap_or_default();
            }
            if let (Database::Cockroach, TableConstraint::Check(check)) = (self.database, rule) {
                // `check_a_b`, in the order of the text.
                let mut first = "check".to_owned();
                let mut used = BTreeSet::new();
                let _ = visit_expressions(&check.expr, |expr| {
                    if let Expr::Identifier(name) = expr
                        && columns.contains(&lower(name))
                        && used.insert(lower(name))
                    {
                        first = format!("{first}_{}", lower(name));
                    }
                    ControlFlow::<()>::Continue(())
                });
                let numbered = (1..).map(|at| format!("{first}{at}"));
                let mut names = std::iter::once(first.clone()).chain(numbered);
                let free = names.find(|name| !own().any(|own| own == name));
                return free.unwrap_or_default();
            }
            let parts: Vec<_> = std::iter::once(last(owner))
                .chain(used.iter().map(String::as_str))
                .chain([suffix])
                .collect();
            if self.database.is_mysql() {
                // MySQL counts them.
                let start = if suffix == "check" { "chk" } else { "ibfk" };
                let start = format!("{}_{start}_", last(owner));
                let numbers = taken
                    .iter()
                    .filter_map(|name| name.strip_prefix(&start)?.parse::<u32>().ok());
                return format!("{start}{}", numbers.max().unwrap_or(0) + 1);
            }
            let first = parts.join("_");
            let mut name = first.clone();
            let mut count = 0;
            while taken.contains(name.as_str()) {
                count += 1;
                name = format!("{first}{count}");
            }
            name
        });
        Constraint {
            name,
            rule: rule.clone(),
            path: Arc::clone(path),
        }
    }
}

pub(super) fn drop_rule(
    rules: &mut Vec<Constraint>,
    name: &str,
    if_exists: bool,
) -> Result<(), Failure> {
    let count = rules.len();
    rules.retain(|rule| !is_same_name(name, &rule.name));
    // Keys have names too, and are not kept here.
    let is_key = ["_pkey", "_key", "_pk", "_unique", "_uq", "_excl"]
        .iter()
        .any(|end| name.ends_with(end));
    let is_unclear = rules.len() == count
        && !if_exists
        && !is_key
        && rules
            .iter()
            .any(|rule| matches!(rule.rule, TableConstraint::Check(_)));
    if is_unclear {
        return Err(Failure::Unclear(format!(
            "no earlier migration creates the rule {name}"
        )));
    }
    Ok(())
}

pub(super) fn rename_rule(rules: &mut [Constraint], old: &Ident, new: &Ident) {
    let found = rules
        .iter_mut()
        .find(|rule| is_same_name(&lower(old), &rule.name));
    if let Some(rule) = found {
        rule.name = lower(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_gets_the_name_that_postgresql_gives_it() {
        let mut found = Migrations::default();
        let text = "CREATE TABLE app.a (
              x int CHECK (x > 0) CHECK (x < 9) CONSTRAINT own CHECK (x <> 5),
              y int CHECK (y > x),
              z int REFERENCES app.b (id)
            );";
        found.read(&Arc::from(Path::new("1.sql")), text);
        let rules = found.tables.values().flat_map(|table| &table.constraints);
        let names: Vec<_> = rules.map(|rule| rule.name.as_str()).collect();
        assert_eq!(
            names,
            ["a_x_check", "a_x_check1", "own", "a_check", "a_z_fkey"]
        );
    }
}
