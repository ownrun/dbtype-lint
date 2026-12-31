//! Read the statements that make types and tables, as they are now.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterColumnOperation, AlterTable, AlterTableOperation, ColumnDef, ColumnOption, CreateTable,
    DataType, Expr, Ident, ObjectName, ReferentialAction, Spanned as _, Statement, TableConstraint,
    UserDefinedTypeRepresentation,
};
use sqlparser::keywords::Keyword;
use sqlparser::parser::ParserError;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan};

use crate::report::{Finding, Kind, Place, Unreadable};
use crate::sql::database::{Database, is_computed, table_collation};
use crate::sql::dropped::Dropped;
use crate::sql::item::located;
use crate::sql::migrations::{attached, is_in, last, name_of};
use crate::sql::unique::Uniques;
use crate::sql::{Item, MODIFIERS, ValueType, key, place, triggered, values_in};

#[derive(Debug, Default)]
pub struct Schema {
    pub database: Database,
    pub items: BTreeMap<String, Item>,
    /// The tables, and whether all their columns are known.
    pub tables: BTreeMap<String, bool>,
    /// The conditions of partial indexes and rules over several columns, with their tables.
    pub conditions: Vec<(String, Expr, Arc<Path>)>,
    /// The tables come from migrations. Without them, they are what all migrations lead to.
    pub is_followed: bool,
    /// The last names of tables with a trigger, which can fill any column.
    pub triggered: BTreeSet<String>,
    pub uniques: Uniques,
    pub dropped: Dropped,
    /// The columns that `ON DELETE SET NULL` empties.
    pub emptied: Vec<String>,
    /// Rules that no type can hold: over several columns, or about other kinds of values.
    pub left_out: Vec<(String, Place)>,
    pub findings: Vec<Finding>,
    /// The columns that get a type after their table, with that type.
    pub retyped: Vec<(ObjectName, Ident, DataType, Place)>,
    /// The whole table and the partition of each `ATTACH PARTITION`.
    pub partitions: Vec<(String, String)>,
}

impl Schema {
    /// Add the types and tables of one file. Other statements have no rules for values.
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let tokens = match self.database.tokens(text) {
            Ok(tokens) => tokens,
            Err((at, why)) => {
                return self.refuse(place(path, Span::new(at, at)), "this SQL file", &why);
            }
        };
        self.triggered.extend(triggered(&tokens));
        tokens
            .split(|token| token.token == Token::SemiColon)
            .for_each(|statement| {
                self.uniques.read(self.database, statement);
                self.read_statement(path, statement);
            });
    }

    fn refuse(&mut self, place: Place, what: &str, why: &str) {
        self.findings.push(Finding {
            kind: Kind::NotChecked,
            rule: None,
            title: format!("cannot read {what}"),
            places: vec![(place, why.to_owned())],
            notes: Vec::new(),
        });
    }

    fn read_statement(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        let words: Vec<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::Word(word) => Some((word.keyword, token.span)),
                _ => None,
            })
            .filter(|(word, _)| !MODIFIERS.contains(word))
            .take(2)
            .collect();
        let [(verb, start), (object, _)] = words[..] else {
            return;
        };
        if let Some(names) = attached(tokens) {
            return self.partitions.push(names);
        }
        let is_type_or_table = matches!(object, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE);
        if verb == Keyword::DROP && is_type_or_table {
            return self.drop_item(path, start, tokens);
        }
        let is_relevant = match (verb, object) {
            (Keyword::CREATE, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => true,
            // Owners, defaults and storage settings say nothing about values.
            (Keyword::ALTER, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => {
                changes_values(tokens, start, object)
            }
            _ => false,
        };
        if !is_relevant {
            return self.read_other(tokens, path);
        }
        match self.parse(path, tokens) {
            Ok(Statement::CreateDomain(domain)) => {
                let checks = domain.constraints.iter().filter_map(|constraint| {
                    let TableConstraint::Check(check) = constraint else {
                        return None;
                    };
                    Some(((*check.expr).clone(), Arc::clone(path)))
                });
                let default = domain.default.clone();
                let item = Item::new(
                    self.database,
                    place(path, domain.name.span()),
                    None,
                    &domain.data_type,
                    checks.collect(),
                    default.map(|value| (value, Arc::clone(path))),
                );
                self.items.insert(key(&domain.name), item);
            }
            Ok(Statement::CreateType {
                name,
                representation,
            }) => {
                if let Some(UserDefinedTypeRepresentation::Enum { labels }) = representation {
                    let words = labels.into_iter().map(|label| label.value);
                    let item = Item::listed(place(path, name.span()), words);
                    self.items.insert(key(&name), item);
                }
            }
            Ok(Statement::CreateTable(table)) => self.create_table(path, &table),
            Ok(Statement::AlterTable(alter)) => self.alter_table(path, start, &alter),
            Ok(_) => self.refuse(place(path, start), "a change of a type", NOT_CURRENT),
            Err(err) => {
                if object == Keyword::TABLE {
                    // It exists, but nobody knows with which columns.
                    let name = name_of(tokens);
                    let mut known = self.tables.keys();
                    let known =
                        known.find(|own| own.strip_prefix("public.").unwrap_or(own) == name);
                    self.tables.insert(known.cloned().unwrap_or(name), false);
                }
                self.refuse(place(path, start), "this statement", &err.to_string());
            }
        }
    }

    /// Read the statement, and keep the new types of its columns for `doubt_retyped`.
    fn parse(
        &mut self,
        path: &Arc<Path>,
        tokens: &[TokenWithSpan],
    ) -> Result<Statement, ParserError> {
        use AlterTableOperation as Op;
        let statement = self.database.parse(tokens)?;
        if let Statement::AlterTable(alter) = &statement {
            let retyped = alter.operations.iter().filter_map(|operation| {
                let (column, data_type) = match operation {
                    Op::AlterColumn {
                        column_name: column,
                        op: AlterColumnOperation::SetDataType { data_type, .. },
                    }
                    | Op::ModifyColumn {
                        col_name: column,
                        data_type,
                        ..
                    }
                    | Op::ChangeColumn {
                        old_name: column,
                        data_type,
                        ..
                    } => (column, data_type),
                    _ => return None,
                };
                let place = place(path, column.span);
                Some((alter.name.clone(), column.clone(), data_type.clone(), place))
            });
            self.retyped.extend(retyped);
        }
        Ok(statement)
    }

    /// The files say how the tables are now, and nobody knows their order. So a type that changes
    /// later is not followed, but the first one says nothing anymore.
    pub fn doubt_retyped(&mut self) {
        for (table, column, data_type, place) in std::mem::take(&mut self.retyped) {
            let (table, column) = (key(&table), column.value.to_lowercase());
            // A name without a schema can be a table of any schema.
            let is_same = |own: &str| {
                let plain = |name: &str| name.strip_prefix("public.").unwrap_or(name).to_owned();
                let is_open = !own.contains('.') || !table.contains('.');
                plain(own) == plain(&table) || (is_open && last(own) == last(&table))
            };
            let is_own = |name: &&String| {
                let parts = name.rsplit_once('.');
                parts.is_some_and(|(own, name)| name == column && is_same(own))
            };
            let names: Vec<_> = self.items.keys().filter(is_own).cloned().collect();
            for name in names {
                let Some(mut item) = self.items.remove(&name) else {
                    continue;
                };
                if self.is_other_type(&mut item, &data_type) {
                    let what = "a later statement gives this column another type".to_owned();
                    let place = place.clone();
                    item.retyped = Some(Unreadable { what, place });
                }
                self.items.insert(name, item);
            }
        }
    }

    /// Whether the column holds other values with this type. A `CHECK` can make both the same.
    fn is_other_type(&self, item: &mut Item, data_type: &DataType) -> bool {
        if item.is_type || !matches!(item.data_type, ValueType::Known(_)) {
            return false;
        }
        let (mut other, mut is_array) = self.database.value_type(data_type);
        if item.data_type == other && item.is_array == is_array {
            return false;
        }
        if item.checks.is_empty() {
            return true;
        }
        let first = self.values(item);
        let mut swap = |item: &mut Item| {
            std::mem::swap(&mut item.data_type, &mut other);
            std::mem::swap(&mut item.is_array, &mut is_array);
        };
        swap(item);
        let later = self.values(item);
        swap(item);
        // A type that is not in the files, such as `pg_catalog.text`, leaves the `CHECK` as it is.
        matches!((first, later), (Ok(first), Ok(later))
            if first.beyond_missing(&later) != Ok(None) || later.beyond_missing(&first) != Ok(None))
    }

    fn create_table(&mut self, path: &Arc<Path>, table: &CreateTable) {
        let name = key(&table.name);
        if table.query.is_some() {
            let what = format!("{name}: columns that a query makes");
            self.left_out.push((what, place(path, table.name.span())));
        }
        let has_all = table.query.is_none()
            && table.like.is_none()
            && table.inherits.is_none()
            && table.partition_of.is_none();
        self.tables.insert(name.clone(), has_all);
        let collation = table_collation(&table.table_options.to_string());
        table
            .columns
            .iter()
            .for_each(|column| self.create_column(path, &name, column, collation.as_deref()));
        let keys = table.columns.iter().flat_map(|column| {
            let options = column.options.iter();
            options.filter_map(move |option| match &option.option {
                ColumnOption::ForeignKey(key) => Some((column, key)),
                _ => None,
            })
        });
        keys.filter(|(_, key)| key.on_delete == Some(ReferentialAction::SetNull))
            .for_each(|(column, _)| self.emptied.push(column_key(&name, &column.name)));
        let columns: Vec<_> = table.columns.iter().map(|c| c.name.clone()).collect();
        // A rule after one column can be about another.
        let others = table.columns.iter().flat_map(|column| {
            column
                .options
                .iter()
                .filter_map(|option| match &option.option {
                    ColumnOption::Check(check) if !is_in(&check.expr, &column.name.value) => {
                        Some(TableConstraint::Check(check.clone()))
                    }
                    _ => None,
                })
        });
        let rules = table.constraints.iter().cloned().chain(others);
        rules.for_each(|rule| self.constrain(path, &name, &columns, &rule));
    }

    fn create_column(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
        collation: Option<&str>,
    ) {
        let options = column.options.iter().map(|option| &option.option);
        let own = |expr: &Expr| (expr.clone(), Arc::clone(path));
        let checks = options.clone().filter_map(|option| match option {
            ColumnOption::Check(check)
                if check.enforced != Some(false) && is_in(&check.expr, &column.name.value) =>
            {
                Some(own(&check.expr))
            }
            _ => None,
        });
        let default = options.clone().find_map(|option| match option {
            ColumnOption::Default(value) => Some(own(value)),
            _ => None,
        });
        let column_name = column.name.value.to_lowercase();
        let mut item = Item::new(
            self.database,
            place(path, column.name.span),
            Some(&column_name),
            &column.data_type,
            checks.collect(),
            default,
        );
        item.collation = self.database.collation(options.clone(), collation);
        item.takes_null = Database::takes_null(&column.data_type, options.clone());
        item.is_filled = self.database.fills(&column.data_type, options.clone());
        item.is_computed = is_computed(options.clone());
        item.is_reference = options
            .clone()
            .any(|option| matches!(option, ColumnOption::ForeignKey(_)));
        self.items.insert(column_key(table, &column.name), item);
    }

    fn alter_table(&mut self, path: &Arc<Path>, start: Span, alter: &AlterTable) {
        let name = key(&alter.name);
        let prefix = format!("{name}.");
        let columns: Vec<_> = self
            .items
            .keys()
            .filter_map(|item| item.strip_prefix(&prefix))
            .map(Ident::new)
            .collect();
        alter
            .operations
            .iter()
            .for_each(|operation| match operation {
                AlterTableOperation::AddConstraint { constraint, .. } => {
                    self.constrain(path, &name, &columns, constraint);
                }
                AlterTableOperation::AlterColumn { column_name, op } => {
                    self.alter_null(&name, column_name, op);
                }
                AlterTableOperation::AddColumn { .. }
                | AlterTableOperation::DropColumn { .. }
                | AlterTableOperation::RenameColumn { .. }
                | AlterTableOperation::ModifyColumn { .. }
                | AlterTableOperation::ChangeColumn { .. }
                | AlterTableOperation::DropConstraint { .. } => {
                    self.tables.insert(name.clone(), false);
                    self.refuse(place(path, start), "a change of a table", NOT_CURRENT);
                }
                _ => {}
            });
    }

    /// `pg_dump` writes a partition as a table of its own, and most of them repeat the columns and rules
    /// of the whole table. One with rules of its own stays, and these can come after `ATTACH`.
    pub fn leave_out_partitions(&mut self) {
        let is_own = |name: &str, end: &str, table: &str| {
            let parts = name.rsplit_once(end);
            parts.is_some_and(|(own, _)| own.strip_prefix("public.").unwrap_or(own) == table)
        };
        let is_table = |name: &str, table: &str| is_own(&format!("{name}."), ".", table);
        let all = |table: &str| {
            let mut tables = self.tables.iter();
            tables.find(|(name, has_all)| **has_all && is_table(name, table))?;
            let columns = self.items.iter();
            let columns = columns.filter(|(name, item)| !item.is_type && is_own(name, ".", table));
            let columns = columns.map(|(name, item)| format!("{}: {}", last(name), item.shown()));
            let conditions = self.conditions.iter();
            let conditions = conditions.filter(|(name, ..)| is_table(name, table));
            let left_out = self.left_out.iter();
            let left_out = left_out.filter(|(what, _)| is_own(what, ": ", table));
            let said = columns
                .chain(conditions.map(|(_, rule, _)| rule.to_string()))
                .chain(left_out.filter_map(|(what, _)| Some(what.rsplit_once(": ")?.1.to_owned())));
            Some(said.collect::<BTreeSet<_>>())
        };
        let mut parts = std::mem::take(&mut self.partitions);
        parts.retain(|(whole, part)| all(part).is_some_and(|said| all(whole) == Some(said)));
        for (_, part) in &parts {
            self.items
                .retain(|name, item| item.is_type || !is_own(name, ".", part));
            self.conditions.retain(|(name, ..)| !is_table(name, part));
            self.left_out.retain(|(what, _)| !is_own(what, ": ", part));
            for (name, has_all) in &mut self.tables {
                *has_all &= !is_table(name, part);
            }
        }
    }

    /// `ALTER TABLE users ALTER COLUMN name SET NOT NULL`, and the condition of an index.
    fn read_other(&mut self, tokens: &[TokenWithSpan], path: &Arc<Path>) {
        let words = tokens.iter().filter_map(|token| match &token.token {
            Token::Word(word) => Some(word.keyword),
            _ => None,
        });
        let words: Vec<_> = words.take(3).collect();
        let is_known = matches!(
            words[..],
            [Keyword::ALTER, Keyword::TABLE, ..]
                | [Keyword::CREATE, Keyword::INDEX, ..]
                | [Keyword::CREATE, Keyword::UNIQUE, Keyword::INDEX]
        );
        if !is_known {
            return;
        }
        let alter = match self.parse(path, tokens) {
            Ok(Statement::AlterTable(alter)) => alter,
            Ok(Statement::CreateIndex(index)) => {
                let table = key(&index.table_name);
                let condition = index.predicate.map(|expr| (table, expr, Arc::clone(path)));
                return self.conditions.extend(condition);
            }
            _ => return,
        };
        for operation in &alter.operations {
            if let AlterTableOperation::AlterColumn { column_name, op } = operation {
                self.alter_null(&key(&alter.name), column_name, op);
            }
        }
    }

    fn alter_null(&mut self, table: &str, column: &Ident, change: &AlterColumnOperation) {
        let takes_null = match change {
            AlterColumnOperation::SetNotNull => false,
            AlterColumnOperation::DropNotNull => true,
            // Such as `SET DEFAULT nextval('orders_id_seq')` in a dump.
            _ => {
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.is_filled = true;
                }
                return;
            }
        };
        if let Some(item) = self.items.get_mut(&column_key(table, column)) {
            item.takes_null = Some(takes_null);
        }
    }

    /// Give the rule of a table to its column, if it is about only one.
    pub fn constrain(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        columns: &[Ident],
        constraint: &TableConstraint,
    ) {
        match constraint {
            TableConstraint::ForeignKey(key) => key.columns.iter().for_each(|column| {
                if key.on_delete == Some(ReferentialAction::SetNull) {
                    self.emptied.push(column_key(table, column));
                }
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.is_reference = true;
                }
            }),
            TableConstraint::PrimaryKey(key) => key.columns.iter().for_each(|column| {
                let Expr::Identifier(column) = &column.column.expr else {
                    return;
                };
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.takes_null = Some(false);
                    item.is_filled = true;
                }
            }),
            TableConstraint::Check(check) if check.enforced != Some(false) => {
                let text = check.expr.to_string();
                let words = values_in(&text);
                let is_used = |column: &&Ident| {
                    let mut words = words.iter();
                    words.any(|word| word.eq_ignore_ascii_case(&column.value))
                };
                let used: Vec<_> = columns.iter().filter(is_used).collect();
                if let [column] = used[..] {
                    if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                        item.checks.push(located(path, &check.expr));
                    }
                } else if used
                    .iter()
                    .any(|column| self.items.contains_key(&column_key(table, column)))
                {
                    let names: Vec<_> = used.iter().map(|column| column.value.as_str()).collect();
                    let what = format!("{table}: a rule over {}", names.join(", "));
                    self.left_out.push((what, located(path, &check.expr).1));
                    let own = (table.to_owned(), (*check.expr).clone(), Arc::clone(path));
                    self.conditions.push(own);
                }
            }
            _ => {}
        }
    }

    /// `DROP` of something that was read before.
    fn drop_item(&mut self, path: &Arc<Path>, start: Span, tokens: &[TokenWithSpan]) {
        // A comment above it can name another table.
        let words = tokens.iter().map(|token| match &token.token {
            Token::Whitespace(_) => " ".to_owned(),
            token => token.to_string(),
        });
        let text = words.collect::<String>();
        let text = text.replace(['"', '`'], "").to_lowercase();
        let is_named = |name: &str| text.split([' ', ',', '\n', '\t']).any(|word| word == name);
        let is_dropped = |(name, item): (&String, &Item)| {
            let table = name.rsplit_once('.').map_or("", |(table, _)| table);
            is_named(if item.is_type { name } else { table })
        };
        if self.items.iter().any(is_dropped) {
            self.refuse(
                place(path, start),
                "a change of a type or table",
                NOT_CURRENT,
            );
        }
    }
}

const NOT_CURRENT: &str =
    "give the tables and types as they are now, for example from pg_dump --schema-only";

fn column_key(table: &str, column: &Ident) -> String {
    format!("{table}.{}", column.value.to_lowercase())
}

/// Whether an `ALTER` can change which values are accepted. `start` is the place of that word.
fn changes_values(tokens: &[TokenWithSpan], start: Span, object: Keyword) -> bool {
    let next = |at: usize| {
        let mut rest = tokens[at + 1..].iter();
        rest.find(|token| !matches!(token.token, Token::Whitespace(_)))
    };
    // `pg_dump` writes `ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY`.
    let is_identity = |at: usize| {
        next(at).is_some_and(|token| token.token.to_string().eq_ignore_ascii_case("generated"))
    };
    tokens
        .iter()
        .enumerate()
        .any(|(at, token)| match &token.token {
            Token::Word(word) => {
                !is_identity(at)
                    && matches!(
                        word.keyword,
                        Keyword::ADD | Keyword::DROP | Keyword::RENAME | Keyword::TYPE
                    )
                    && token.span != start
                    && word.keyword != object
            }
            _ => false,
        })
}
