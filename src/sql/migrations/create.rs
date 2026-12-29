//! Create tables with their columns, and types.

use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    ColumnDef, ColumnOption, CreateTable, CreateTableLikeKind, ObjectName, Spanned as _,
    TableConstraint,
};

use crate::sql::database::{Database, is_computed, table_collation};
use crate::sql::migrations::table::{
    Body, Column, Constraint, Failure, NOT_CREATED, Table, Type, default_of, plain_type,
};
use crate::sql::migrations::{Migrations, find, known, last, lower};
use crate::sql::place;

impl Migrations {
    pub(super) fn create_type(
        &mut self,
        path: &Arc<Path>,
        name: &ObjectName,
        body: Body,
        constraints: &[TableConstraint],
        replaces: bool,
    ) -> Result<(), (String, Failure)> {
        let found = known(name);
        if self.types.contains_key(&found) && !replaces {
            return Err((found, Failure::Exists));
        }
        let ty = Type {
            place: place(path, name.span()),
            body,
            constraints: Vec::new(),
            doubt: None,
        };
        self.types.insert(found.clone(), ty);
        for rule in constraints {
            let rule = self.named(&found, &[], rule, None, path);
            if let Some(ty) = self.types.get_mut(&found) {
                ty.constraints.push(rule);
            }
        }
        Ok(())
    }

    pub(super) fn create_table(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        table: &CreateTable,
        replaces: bool,
    ) -> Result<(), Failure> {
        // A partition has the columns and rules of its table.
        if table.temporary || table.partition_of.is_some() {
            self.ignored.insert(name.to_owned());
            return Ok(());
        }
        if self.tables.contains_key(name) {
            if table.if_not_exists {
                return Ok(());
            }
            if !replaces {
                return Err(Failure::Exists);
            }
        }
        self.ignored.remove(name);
        let created = Table {
            place: place(path, table.name.span()),
            columns: Vec::new(),
            constraints: Vec::new(),
            collation: table_collation(&table.table_options.to_string()),
            has_others: table.query.is_some() || table.like.is_some() || table.inherits.is_some(),
            is_unsure: false,
            indexes: Vec::new(),
        };
        if self.copy_table(name, &created, table.like.as_ref()) {
            return Ok(());
        }
        self.tables.insert(name.to_owned(), created);
        let (columns, rules) = (table.columns.iter(), table.constraints.iter());
        // The names of the rules depend on their order.
        let is_late = self.database == Database::Cockroach;
        columns.clone().try_for_each(|column| {
            self.push_column(path, name, column)?;
            if is_late {
                Ok(())
            } else {
                self.own_rules(path, name, column)
            }
        })?;
        rules
            .clone()
            .try_for_each(|rule| self.constrain(path, name, rule, None))?;
        if is_late {
            columns
                .clone()
                .try_for_each(|column| self.own_rules(path, name, column))?;
        }
        if self.database == Database::Mysql {
            self.count_rules(name, table);
        }
        Ok(())
    }

    /// MySQL counts the rules without a name in the order of the text, also those between the columns.
    fn count_rules(&mut self, name: &str, table: &CreateTable) {
        let columns = table.columns.iter().flat_map(|column| &column.options);
        let own = columns.filter_map(|option| option.name.as_ref());
        let rules = table.constraints.iter().filter_map(|rule| match rule {
            TableConstraint::Check(check) => check.name.as_ref(),
            _ => None,
        });
        let named: Vec<_> = own.chain(rules).map(lower).collect();
        let Some(created) = self.tables.get_mut(name) else {
            return;
        };
        let mut unnamed: Vec<_> = created
            .constraints
            .iter_mut()
            .filter(|rule| !named.contains(&rule.name))
            .filter_map(|rule| match &rule.rule {
                TableConstraint::Check(check) => Some((check.expr.span().start, &mut rule.name)),
                _ => None,
            })
            .collect();
        unnamed.sort_by_key(|(start, _)| *start);
        let numbers = (1..).zip(unnamed);
        numbers.for_each(|(at, (_, rule))| *rule = format!("{}_chk_{at}", last(name)));
    }

    /// `CREATE TABLE a LIKE b` in MySQL has the columns and rules of `b`.
    fn copy_table(&mut self, name: &str, new: &Table, like: Option<&CreateTableLikeKind>) -> bool {
        let Some(CreateTableLikeKind::Plain(like)) = like else {
            return false;
        };
        let found = find(&self.tables, &known(&like.name));
        let Some(table) = found.as_ref().and_then(|found| self.tables.get(found)) else {
            return false;
        };
        let mut copy = Table {
            place: new.place.clone(),
            ..table.clone()
        };
        let is_check = |rule: &Constraint| matches!(rule.rule, TableConstraint::Check(_));
        copy.constraints.retain(is_check);
        if self.database == Database::Mariadb {
            self.tables.insert(name.to_owned(), copy);
            return true;
        }
        // MySQL counts them in the order of their old names.
        // shortcut: a rule with `NOT ENFORCED` counts too. Keep such rules if a copied table has one.
        copy.constraints.sort_by(|a, b| a.name.cmp(&b.name));
        let rules = copy.constraints.iter_mut().enumerate();
        rules.for_each(|(at, rule)| rule.name = format!("{}_chk_{}", last(name), at + 1));
        self.tables.insert(name.to_owned(), copy);
        true
    }

    pub(super) fn table(&mut self, name: &str) -> Result<&mut Table, Failure> {
        self.tables
            .get_mut(name)
            .ok_or_else(|| Failure::from(NOT_CREATED))
    }

    pub(super) fn add_column(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        self.push_column(path, table, column)?;
        self.own_rules(path, table, column)
    }

    fn push_column(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        let database = self.database;
        let options = || column.options.iter().map(|option| &option.option);
        let default = default_of(path, options());
        let added = Column {
            name: lower(&column.name),
            place: place(path, column.name.span),
            data_type: plain_type(&column.data_type),
            default,
            collation: database.collation(options(), self.table(table)?.collation.as_deref()),
            doubt: None,
            takes_null: Database::takes_null(&column.data_type, options()),
            is_computed: is_computed(options()),
            resized: None,
            is_filled: database.fills(&column.data_type, options())
                && default_of(path, options()).is_none(),
            is_key: options().any(|option| matches!(option, ColumnOption::PrimaryKey(_))),
        };
        self.table(table)?.columns.push(added);
        Ok(())
    }
}
