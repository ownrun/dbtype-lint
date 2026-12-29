//! The keys and unique indexes of each table. `ON CONFLICT (email)` needs one with exactly its columns.

use std::collections::{BTreeMap, BTreeSet};

use sqlparser::ast::{
    AlterIndexOperation, AlterTableOperation as Op, ColumnDef, ColumnOption, Expr, Ident,
    IndexColumn, ObjectType, RenameTableNameKind, Statement, TableConstraint,
};
use sqlparser::tokenizer::{Token, TokenWithSpan};

use crate::sql::database::Database;
use crate::sql::migrations::{beside, find, known, last, lower};

#[derive(Debug, Clone)]
struct Unique {
    name: String,
    columns: BTreeSet<String>,
    /// Only for the rows that a condition picks.
    is_partial: bool,
    /// A constraint. An index alone has no name for `ON CONSTRAINT`.
    is_rule: bool,
}

/// If a change is not clear, a key stays. That only hides a mistake in the code.
#[derive(Debug, Clone, Default)]
pub struct Uniques {
    tables: BTreeMap<String, Vec<Unique>>,
    /// The words of statements about keys that cannot be followed.
    unclear: Vec<BTreeSet<String>>,
}

impl Uniques {
    pub fn read(&mut self, database: Database, tokens: &[TokenWithSpan]) {
        let words = tokens.iter().filter_map(|token| match &token.token {
            Token::Whitespace(_) => None,
            token => Some(token.to_string().to_lowercase()),
        });
        let words: Vec<_> = words.collect();
        // The data of a dump and comments can have the same words.
        let starts = [
            "create", "alter", "drop", "do", "select", "call", "execute", "with",
        ];
        let is_start = words.first().is_some_and(|w| starts.contains(&w.as_str()));
        // MySQL has no `ON CONFLICT`.
        if !is_start || database.is_mysql() {
            return;
        }
        let is_followed = match words[0].as_str() {
            "create" | "alter" | "drop" => {
                let statement = database.parse(tokens);
                statement.is_ok_and(|statement| self.apply(statement))
            }
            _ => false,
        };
        let text = words.join(" ").replace("unique_violation", "");
        if !is_followed && (text.contains("unique") || text.contains("primary key")) {
            let words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
            self.unclear.push(words.map(str::to_owned).collect());
        }
    }

    pub fn extend(&mut self, other: Self) {
        self.tables.extend(other.tables);
        self.unclear.extend(other.unclear);
    }

    /// Whether `ON CONFLICT` with these columns finds its key. If that is not clear, it does.
    pub fn has(&self, table: &str, columns: &BTreeSet<String>, has_condition: bool) -> bool {
        let table = table.strip_prefix("public.").unwrap_or(table);
        let Some(all) = self.tables.get(table) else {
            return true;
        };
        let mut all = all.iter();
        self.is_unclear(table)
            || all.any(|one| one.columns == *columns && (has_condition || !one.is_partial))
    }

    /// Whether `ON CONFLICT ON CONSTRAINT` finds the name. If that is not clear, it does.
    pub fn has_rule(&self, table: &str, name: &str) -> bool {
        let table = table.strip_prefix("public.").unwrap_or(table);
        let Some(all) = self.tables.get(table) else {
            return true;
        };
        // PostgreSQL adds a number to a name that is taken, and cuts a long one.
        let is_odd = name.len() > 60 || name.ends_with(|c: char| c.is_ascii_digit());
        let mut all = all.iter();
        is_odd || self.is_unclear(table) || all.any(|one| one.is_rule && one.name == name)
    }

    /// A statement that names no table can be about each of them.
    fn is_unclear(&self, table: &str) -> bool {
        self.unclear.iter().any(|words| {
            words.contains(last(table)) || !self.tables.keys().any(|one| words.contains(last(one)))
        })
    }

    /// Whether the statement is one that this follows.
    fn apply(&mut self, statement: Statement) -> bool {
        match statement {
            Statement::CreateTable(table) if !table.temporary => {
                let name = known(&table.name);
                self.tables.entry(name.clone()).or_default();
                table.columns.iter().for_each(|one| self.column(&name, one));
                let rules = table.constraints.iter();
                rules.for_each(|rule| self.constrain(&name, rule));
            }
            Statement::CreateIndex(index) if index.unique => {
                let Some(table) = find(&self.tables, &known(&index.table_name)) else {
                    return false;
                };
                let name = index.name.as_ref().map(known).unwrap_or_default();
                let is_partial = index.predicate.is_some();
                self.add(
                    &table,
                    last(&name).to_owned(),
                    &index.columns,
                    is_partial,
                    false,
                );
            }
            Statement::AlterIndex {
                name,
                operation: AlterIndexOperation::RenameIndex { index_name },
            } => {
                let (old, new) = (known(&name), known(&index_name));
                let all = self.tables.values_mut().flatten();
                all.filter(|one| one.name == last(&old))
                    .for_each(|one| last(&new).clone_into(&mut one.name));
            }
            Statement::Drop {
                object_type: ObjectType::Index,
                names,
                ..
            } => names.iter().map(known).for_each(|name| {
                // Two schemas can have an index of the same name.
                let is_it = |one: &Unique| one.name == last(&name);
                let mut all = self.tables.values_mut();
                let all: Vec<_> = all.by_ref().filter(|all| all.iter().any(is_it)).collect();
                if let Ok([only]) = <[_; 1]>::try_from(all) {
                    drop_first(only, last(&name));
                }
            }),
            Statement::Drop {
                object_type: ObjectType::Table,
                names,
                ..
            } => names.iter().for_each(|name| {
                if let Some(name) = find(&self.tables, &known(name)) {
                    self.tables.remove(&name);
                }
            }),
            Statement::AlterTable(alter) => {
                let Some(mut table) = find(&self.tables, &known(&alter.name)) else {
                    return false;
                };
                for operation in &alter.operations {
                    self.alter(&mut table, operation);
                }
            }
            _ => return false,
        }
        true
    }

    fn alter(&mut self, table: &mut String, operation: &Op) {
        let all = self.tables.entry(table.clone()).or_default();
        match operation {
            Op::AddConstraint { constraint, .. } => self.constrain(table, constraint),
            Op::AddColumn { column_def, .. } => self.column(table, column_def),
            // The keys of a column go with it.
            Op::DropColumn { column_names, .. } => {
                let names: Vec<_> = column_names.iter().map(lower).collect();
                all.retain(|one| !names.iter().any(|name| one.columns.contains(name)));
            }
            Op::DropConstraint { name, .. } => drop_first(all, &lower(name)),
            Op::RenameConstraint { old_name, new_name } => all
                .iter_mut()
                .filter(|one| one.name == lower(old_name))
                .for_each(|one| one.name = lower(new_name)),
            Op::RenameColumn {
                old_column_name,
                new_column_name,
            } => all.iter_mut().for_each(|one| {
                if one.columns.remove(&lower(old_column_name)) {
                    one.columns.insert(lower(new_column_name));
                }
            }),
            Op::RenameTable { table_name } => {
                let (RenameTableNameKind::As(new) | RenameTableNameKind::To(new)) = table_name;
                let new = beside(table, last(&known(new)));
                let all = self.tables.remove(table).unwrap_or_default();
                self.tables.insert(new.clone(), all);
                *table = new;
            }
            _ => {}
        }
    }

    fn column(&mut self, table: &str, column: &ColumnDef) {
        let own = [IndexColumn::from(column.name.clone())];
        for option in &column.options {
            let end = match &option.option {
                ColumnOption::PrimaryKey(_) => "pkey",
                ColumnOption::Unique(_) => "key",
                _ => continue,
            };
            self.add_rule(table, option.name.as_ref(), &own, end);
        }
    }

    fn constrain(&mut self, table: &str, rule: &TableConstraint) {
        match rule {
            TableConstraint::PrimaryKey(key) => {
                self.add_rule(table, key.name.as_ref(), &key.columns, "pkey");
            }
            TableConstraint::Unique(key) => {
                self.add_rule(table, key.name.as_ref(), &key.columns, "key");
            }
            // The index has the name of the rule then.
            TableConstraint::PrimaryKeyUsingIndex(key) | TableConstraint::UniqueUsingIndex(key) => {
                let all = self.tables.get_mut(table).into_iter().flatten();
                let own = all.filter(|one| one.name == lower(&key.index_name));
                let name = lower(key.name.as_ref().unwrap_or(&key.index_name));
                own.for_each(|one| {
                    one.name.clone_from(&name);
                    one.is_rule = true;
                });
            }
            // It has a name for `ON CONSTRAINT`, and no columns for `ON CONFLICT (email)`.
            TableConstraint::Exclude(rule) => {
                self.add_rule(table, rule.name.as_ref(), &[], "excl");
            }
            _ => {}
        }
    }

    /// PostgreSQL makes a name such as `users_email_key`, and a later migration can use it.
    fn add_rule(&mut self, table: &str, name: Option<&Ident>, columns: &[IndexColumn], end: &str) {
        let name = name.map(lower).unwrap_or_else(|| {
            let columns = columns.iter().filter_map(plain);
            let columns = columns.filter(|_| end != "pkey");
            let parts = std::iter::once(last(table).to_owned()).chain(columns);
            let parts: Vec<_> = parts.chain([end.to_owned()]).collect();
            parts.join("_")
        });
        self.add(table, name, columns, false, true);
    }

    /// `ON CONFLICT (email)` never finds an index on `lower(email)`.
    fn add(
        &mut self,
        table: &str,
        name: String,
        columns: &[IndexColumn],
        is_partial: bool,
        is_rule: bool,
    ) {
        if let Some(columns) = columns.iter().map(plain).collect() {
            let all = self.tables.entry(table.to_owned()).or_default();
            all.push(Unique {
                name,
                columns,
                is_partial,
                is_rule,
            });
        }
    }
}

/// Two keys can have the same name here, where PostgreSQL adds a number to the second.
fn drop_first(all: &mut Vec<Unique>, name: &str) {
    if let Some(at) = all.iter().position(|one| one.name == name) {
        all.remove(at);
    }
}

fn plain(column: &IndexColumn) -> Option<String> {
    let mut expr = &column.column.expr;
    while let Expr::Nested(inner) | Expr::Collate { expr: inner, .. } = expr {
        expr = inner;
    }
    match expr {
        Expr::Identifier(name) => Some(lower(name)),
        _ => None,
    }
}
