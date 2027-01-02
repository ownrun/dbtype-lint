//! Follow migrations, in their order, to the tables and types that they leave.
//!
//! A change that cannot be followed puts what it touches in doubt. That is `not checked` later, and
//! everything else is compared as usual.

mod alter;
mod change;
mod create;
mod doubt;
mod rules;
mod scripts;
mod table;
mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{AlterIndexOperation, Expr, Ident, ObjectName, Statement, TableConstraint};
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan};

use crate::report::Place;
use crate::sql::database::{Database, keyword};
use crate::sql::dropped::Dropped;
use crate::sql::unique::Uniques;
use crate::sql::{self, Schema, key, place, values_in};
use table::{Body, Table, Type};
pub use words::{attached, name_of};
use words::{dynamic_change, start};

#[derive(Debug, Clone, Default)]
pub struct Migrations {
    database: Database,
    tables: BTreeMap<String, Table>,
    types: BTreeMap<String, Type>,
    /// Tables that are gone after the migration, or that could not be read.
    ignored: BTreeSet<String>,
    left_out: Vec<(String, Place)>,
    triggered: BTreeSet<String>,
    uniques: Uniques,
    dropped: Dropped,
    /// A function can add columns to all tables.
    adds_everywhere: bool,
}

/// Whether the file takes a migration back. `has` tells whether there is a file with that name.
pub fn is_down(path: &Path, has: impl Fn(&Path) -> bool) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // `V2__scale_down.sql` can be a normal migration.
    let up = name.strip_suffix("_down.sql");
    let up = up.map(|name| path.with_file_name(format!("{name}_up.sql")));
    name == "down.sql" || name.ends_with(".down.sql") || up.is_some_and(|up| has(&up))
}

/// Sorts `V2__b.sql` before `V10__a.sql`. Prisma and Diesel sort their folders as texts, and Diesel
/// leaves out the dashes: `20250625_b` is after `20250409154352_a`.
pub fn order(path: &Path) -> Vec<(u128, String)> {
    let folder = path.parent().and_then(Path::file_name);
    let folder = folder.unwrap_or_default().to_string_lossy();
    let version = match path.file_name().and_then(|name| name.to_str()) {
        Some("migration.sql") => Some(folder.into_owned()),
        Some("up.sql") => folder.split('_').next().map(|own| own.replace('-', "")),
        _ => None,
    };
    let above = path.parent().and_then(Path::parent);
    let (path, version) = match (above, version) {
        (Some(above), Some(version)) => (above.join(""), Some(version)),
        _ => (path.to_owned(), None),
    };
    let text = path.to_string_lossy();
    let mut parts = vec![(0_u128, String::new())];
    let mut was_digit = false;
    for c in text.chars() {
        if c.is_ascii_digit() != was_digit && c.is_ascii_digit() {
            parts.push((0, String::new()));
        }
        was_digit = c.is_ascii_digit();
        if let Some((number, rest)) = parts.last_mut() {
            match c.to_digit(10) {
                Some(digit) => *number = number.saturating_mul(10).saturating_add(digit.into()),
                None => rest.push(c),
            }
        }
    }
    parts.extend(version.map(|version| (0, version)));
    parts
}

pub(crate) fn lower(name: &Ident) -> String {
    name.value.to_lowercase()
}

pub(crate) fn last(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The name with the schema of the other one.
pub(crate) fn beside(other: &str, name: &str) -> String {
    match other.rsplit_once('.') {
        Some((schema, _)) => format!("{schema}.{name}"),
        None => name.to_owned(),
    }
}

/// `public` is where a name without a schema goes.
pub(crate) fn known(name: &ObjectName) -> String {
    let name = key(name);
    name.strip_prefix("public.").unwrap_or(&name).to_owned()
}

fn object(name: &str) -> ObjectName {
    ObjectName::from(name.split('.').map(Ident::new).collect::<Vec<_>>())
}

/// The key of a name, which can leave out the schema if only one has the name.
pub(crate) fn find<T>(all: &BTreeMap<String, T>, name: &str) -> Option<String> {
    if all.contains_key(name) {
        return Some(name.to_owned());
    }
    let mut found = all.keys().filter(|key| last(key) == name);
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn is_in(expr: &Expr, column: &str) -> bool {
    let words = values_in(&expr.to_string());
    words.iter().any(|word| word.eq_ignore_ascii_case(column))
}

/// Tools that keep both directions in one file start the second one with such a line.
fn up_part(text: &str) -> &str {
    let is_down = |line: &str| {
        let line = line.trim().to_lowercase();
        line.starts_with("-- migrate:down") || line.starts_with("-- +goose down")
    };
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        if is_down(line) {
            return &text[..end];
        }
        end += line.len();
    }
    text
}

impl Migrations {
    pub fn new(database: Database) -> Self {
        Self {
            database,
            ..Self::default()
        }
    }

    /// Apply one file.
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let text = up_part(text);
        let tokens = match self.database.tokens(text) {
            Ok(tokens) => tokens,
            Err((at, why)) => {
                let place = place(path, Span::new(at, at));
                self.doubt_words(text, &why, &place);
                self.left_out
                    .push((format!("a migration that cannot be read: {why}"), place));
                return;
            }
        };
        self.triggered.extend(sql::triggered(&tokens));
        let tokens = if self.database.is_mysql() {
            self.without_procedures(path, tokens)
        } else {
            tokens
        };
        tokens
            .split(|token| token.token == Token::SemiColon)
            .for_each(|statement| {
                self.uniques.read(self.database, statement);
                self.dropped.read(self.database, path, statement);
                self.read_statement(path, statement);
            });
    }

    fn read_statement(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        let words: Vec<_> = tokens.iter().filter_map(keyword).take(5).collect();
        let Some(first) = tokens.iter().find(|token| keyword(token).is_some()) else {
            return;
        };
        let here = place(path, first.span);
        let bodies = tokens.iter().filter_map(|token| match &token.token {
            Token::DollarQuotedString(body) => {
                let tag = body.tag.as_ref().map_or(0, String::len) + 2;
                Some((body.value.as_str(), token.span.start, tag))
            }
            Token::SingleQuotedString(body) => Some((body.as_str(), token.span.start, 1)),
            _ => None,
        });
        match words[..] {
            [Keyword::DO, ..] => bodies.for_each(|(body, start, skipped)| {
                self.read_script(path, body, start, skipped, &here);
            }),
            // `SET @change = 'ALTER TABLE ...'; PREPARE statement FROM @change;`
            [
                Keyword::SET | Keyword::PREPARE | Keyword::SELECT | Keyword::WITH,
                ..,
            ] if self.database.is_mysql() => self.read_prepared(path, tokens, &here),
            // `SELECT add_time_columns('orders')`
            [Keyword::SELECT | Keyword::CALL, ..] => bodies.for_each(|(body, ..)| {
                let name = body.replace('"', "").to_lowercase();
                let tables = self.tables.iter_mut();
                tables
                    .filter(|(own, _)| **own == name || last(own) == name)
                    .for_each(|(_, table)| table.is_unsure = true);
            }),
            [Keyword::DROP, Keyword::SCHEMA, ..] => self.drop_schemas(tokens),
            [Keyword::CREATE, ..]
                if words.contains(&Keyword::FUNCTION) || words.contains(&Keyword::PROCEDURE) =>
            {
                let texts: Vec<_> = bodies.map(|(body, ..)| body).collect();
                let text = texts.join(" ");
                if let Some(change) = dynamic_change(&text) {
                    let text = text.to_lowercase();
                    let mut catalogs = ["information_schema", "pg_tables", "pg_class"].iter();
                    // It can run for every table, also for those that come later.
                    self.adds_everywhere |= change == Keyword::ALTER
                        && text.split_whitespace().any(|word| word == "add")
                        && catalogs.any(|name| text.contains(name));
                    let what = "a function that can change tables or types".to_owned();
                    self.left_out.push((what, here));
                }
            }
            [Keyword::CREATE, Keyword::INDEX, ..]
            | [Keyword::CREATE, Keyword::UNIQUE, Keyword::INDEX, ..]
            | [Keyword::ALTER | Keyword::DROP, Keyword::INDEX, ..] => {
                self.read_index(path, tokens);
            }
            _ if start(tokens) == tokens.iter().position(|token| keyword(token).is_some()) => {
                if let Err((name, why)) = self.change(path, tokens, true) {
                    self.give_up(&name, why, &here);
                }
            }
            _ => {}
        }
    }

    /// The condition in `CREATE INDEX one ON users (name) WHERE status = 'new'`.
    fn read_index(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        match self.database.parse(tokens) {
            Ok(Statement::CreateIndex(index)) => {
                let table = find(&self.tables, &known(&index.table_name));
                let table = table.and_then(|name| self.tables.get_mut(&name));
                let (Some(table), Some(condition)) = (table, index.predicate) else {
                    return;
                };
                let name = index.name.as_ref().map(known).unwrap_or_default();
                let has = table.indexes.iter().any(|(own, ..)| *own == last(&name));
                if !(has && index.if_not_exists) {
                    let own = (last(&name).to_owned(), condition, Arc::clone(path));
                    table.indexes.push(own);
                }
            }
            Ok(Statement::AlterIndex {
                name,
                operation: AlterIndexOperation::RenameIndex { index_name },
            }) => {
                let (old, new) = (known(&name), known(&index_name));
                let indexes = self
                    .tables
                    .values_mut()
                    .flat_map(|table| &mut table.indexes);
                let renamed = indexes.filter(|(own, ..)| own == last(&old));
                renamed.for_each(|(own, ..)| last(&new).clone_into(own));
            }
            Ok(Statement::Drop { names, .. }) => {
                let names: Vec<_> = names.iter().map(known).collect();
                let is_dropped = |own: &str| names.iter().any(|name| last(name) == own);
                let tables = self.tables.values_mut();
                tables.for_each(|table| table.indexes.retain(|(own, ..)| !is_dropped(own)));
            }
            _ => {}
        }
    }

    fn drop_schemas(&mut self, tokens: &[TokenWithSpan]) {
        let names: BTreeSet<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::Word(word) => Some(word.value.to_lowercase()),
                _ => None,
            })
            .collect();
        let is_kept = |name: &String| {
            let schema = name.rsplit_once('.').map_or("public", |(schema, _)| schema);
            !names.contains(schema)
        };
        self.tables.retain(|name, _| is_kept(name));
        self.types.retain(|name, _| is_kept(name));
    }

    /// Give the tables and types to the schema.
    pub fn finish(self, schema: &mut Schema) {
        self.types.into_iter().for_each(|(name, ty)| {
            let checks = ty.constraints.into_iter().filter_map(|rule| {
                let TableConstraint::Check(check) = rule.rule else {
                    return None;
                };
                Some((*check.expr, rule.path))
            });
            let checks = checks.collect();
            let mut item = match ty.body {
                Body::Enum(words) => sql::Item::listed(ty.place, words),
                Body::Domain(base, default) => {
                    let path = Arc::clone(&ty.place.path);
                    let default = default.map(|value| (*value, path));
                    sql::Item::new(schema.database, ty.place, None, &base, checks, default)
                }
            };
            item.doubt = ty.doubt;
            schema.items.insert(name, item);
        });
        self.tables.into_iter().for_each(|(name, table)| {
            let has_all = !table.has_others && !table.is_unsure && !self.adds_everywhere;
            schema.tables.insert(name.clone(), has_all);
            let conditions = table.indexes.iter();
            let conditions = conditions
                .map(|(_, condition, path)| (name.clone(), condition.clone(), Arc::clone(path)));
            schema.conditions.extend(conditions);
            if table.has_others {
                let what = format!("{name}: columns that a query or another table makes");
                schema.left_out.push((what, table.place));
            }
            let columns: Vec<_> = table.columns.iter().map(|c| Ident::new(&c.name)).collect();
            table.columns.into_iter().for_each(|column| {
                let named = Some(column.name.as_str());
                let (data_type, default) = (&column.data_type, column.default);
                let mut item = sql::Item::new(
                    schema.database,
                    column.place,
                    named,
                    data_type,
                    Vec::new(),
                    default,
                );
                item.collation = column.collation;
                item.doubt = column.doubt;
                item.takes_null = column.takes_null;
                item.is_filled = column.is_filled || column.is_key;
                item.is_computed = column.is_computed;
                item.resized = column.resized;
                let key = format!("{name}.{}", column.name);
                schema.items.insert(key, item);
            });
            table
                .constraints
                .iter()
                .for_each(|rule| schema.constrain(&rule.path, &name, &columns, &rule.rule));
        });
        // Otherwise a query on the partition `users` is about `auth.users`.
        self.ignored.into_iter().for_each(|name| {
            schema.tables.entry(name).or_insert(false);
        });
        schema.left_out.extend(self.left_out);
        schema.triggered.extend(self.triggered);
        schema.uniques.extend(self.uniques);
        schema.dropped = self.dropped;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_decide_the_order() {
        let mut names = [
            "V10__a.sql",
            "V2__b.sql",
            "20230102_c.sql",
            "20230101/up.sql",
        ];
        names.sort_by_cached_key(|name| order(Path::new(name)));
        let expected = [
            "20230101/up.sql",
            "20230102_c.sql",
            "V2__b.sql",
            "V10__a.sql",
        ];
        assert_eq!(names, expected);
    }

    /// Real migrations have all of these, and the parser knows none of them.
    #[test]
    fn rare_forms_of_changes_are_followed() {
        let long = "a".repeat(62);
        let long = format!(
            "CREATE TABLE a ({long}bc int CHECK ({long}bc > 0), {long}x int);
             ALTER TABLE a RENAME COLUMN {long}b TO b; ALTER TABLE a DROP COLUMN {long}x;"
        );
        let rule = "r".repeat(70);
        let script = format!(
            "CREATE TABLE a (id int); DO $$ BEGIN
               IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = '{rule}') THEN
                 ALTER TABLE a ADD CONSTRAINT {rule} CHECK (id > 0);
               END IF;
             END $$;"
        );
        let cases = [
            (
                Database::Postgres,
                "CREATE TABLE a (id int); ALTER TABLE a ALTER COLUMN id DROP IDENTITY IF EXISTS;
                 ALTER TABLE a ALTER id DROP IDENTITY;",
                "a: id",
            ),
            (Database::Postgres, &long, "a: b"),
            (Database::Postgres, &script, "a: id"),
            (
                Database::Postgres,
                "CREATE DOMAIN app.short text CONSTRAINT one CHECK (length(value) < 9);
                 CREATE DOMAIN long AS text; CREATE TABLE a (id app.short);",
                "a: id, app.short, long",
            ),
            (
                Database::Postgres,
                "SET LOCAL a.b = 'on';\n\\ir v2.9.1_004.sql\nCREATE TABLE a (id int);\n\\ir b.sql\n\
                 CREATE TABLE b (id int);\nSELECT 'x'\n\\gexec\nCREATE TABLE c (id int);",
                "a: id, b: id, c: id",
            ),
            (
                Database::Postgres,
                "CREATE TABLE \"{{ index .Options \"Namespace\" }}\".\"a\" (id int);
                 CREATE TABLE \"${schema}\".b (id int);",
                "a: id, b: id",
            ),
            (
                Database::Postgres,
                "CREATE TABLE a (id int); INSERT INTO b VALUES ('\n\\end{document}'); DROP TABLE a;
                 CREATE TABLE b (x text);",
                "b: x",
            ),
            (
                Database::Mysql,
                "CREATE TABLE a (id int); ALTER TABLE a RENAME `to`; ALTER TABLE `to` RENAME b;
                 ALTER TABLE b RENAME AS c; ALTER TABLE c RENAME COLUMN id TO x;",
                "c: x",
            ),
            (
                Database::Sqlite,
                "CREATE TABLE a (v FLOAT[512] NOT NULL CHECK (typeof(v) == 'blob'), id INTEGER);
                 ALTER TABLE main.a ADD COLUMN main text; DROP TABLE IF EXISTS main.b;",
                "a: v, id, main",
            ),
        ];
        for (database, text, expected) in cases {
            let mut found = Migrations::new(database);
            found.read(&Arc::from(Path::new("1.sql")), text);
            assert!(found.left_out.is_empty(), "{text}: {:?}", found.left_out);
            let tables = found.tables.iter().map(|(name, table)| {
                let columns: Vec<_> = table.columns.iter().map(|c| c.name.as_str()).collect();
                format!("{name}: {}", columns.join(", "))
            });
            let all: Vec<_> = tables.chain(found.types.keys().cloned()).collect();
            assert_eq!(all.join(", "), expected, "{text}");
        }
        // This is how PostgreSQL renames a column. MySQL refuses it, so it is no name of the table.
        let mut found = Migrations::new(Database::Mysql);
        let text = "CREATE TABLE a (id int); ALTER TABLE a RENAME id TO x;";
        found.read(&Arc::from(Path::new("1.sql")), text);
        assert!(found.tables.contains_key("a"), "{:?}", found.tables);
    }

    #[test]
    fn folders_have_the_order_of_their_tool() {
        let sorted = |expected: &[&str]| {
            let mut names = expected.to_vec();
            names.reverse();
            names.sort_by_cached_key(|name| order(Path::new(name)));
            assert_eq!(names, expected);
        };
        // Prisma
        sorted(&[
            "m/0_init/migration.sql",
            "m/20250409154352_a/migration.sql",
            "m/20250625_b/migration.sql",
            "m/20250701000000_c/migration.sql",
        ]);
        // Diesel
        sorted(&[
            "m/00000000000000_setup/up.sql",
            "m/20140924113530_a/up.sql",
            "m/2017-09-23-182408_b/up.sql",
            "m/2017-09-23-182408-0001_c/up.sql",
            "m/2024-10-24-133507_d/up.sql",
        ]);
    }

    #[test]
    fn an_index_can_get_another_name() {
        let mut found = Migrations::default();
        let text = "CREATE TABLE a (x text);
            CREATE INDEX one ON a (x) WHERE x = 'b';
            CREATE INDEX two ON a (x) WHERE x = 'c';
            ALTER INDEX one RENAME TO three;
            DROP INDEX three;";
        found.read(&Arc::from(Path::new("1.sql")), text);
        let indexes = found.tables.values().flat_map(|table| &table.indexes);
        let names: Vec<_> = indexes.map(|(name, ..)| name.as_str()).collect();
        assert_eq!(names, ["two"]);
    }
}
