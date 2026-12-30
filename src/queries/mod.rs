//! Values that SQL compares with a column, or writes to it, and that the column can never hold: in
//! the queries of the code, in partial indexes and in rules over several columns. Also SQL that always
//! fails.

mod broken;
mod detectors;
mod filled;
pub mod ignore;
mod scope;
mod texts;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{SetExpr, Statement, Visit as _};
use sqlparser::tokenizer::{Span, Token};

use crate::code::{File, Language};
use crate::queries::detectors::{
    Known, dropped, gone, left_out, refused, uneven, unmatched, unnamed_owner, unreadable, wrong,
};
use crate::queries::filled::filled;
use crate::queries::ignore::Ignores;
use crate::queries::scope::{Scope, scope, table_of};
use crate::queries::texts::{Text, is_sql, texts};
use crate::report::{Finding, Kind, Place};
use crate::sql::database::Database;
use crate::sql::{Schema, place};

/// How much of the SQL in the code was checked.
#[derive(Debug, Default)]
pub struct Coverage {
    pub checked: usize,
    /// Why, and where.
    pub skipped: Vec<(&'static str, Place)>,
}

/// Partial indexes, and rules over several columns.
pub fn in_schema(schema: &Schema) -> Vec<(String, Finding)> {
    let all = schema.conditions.iter().flat_map(|(table, expr, path)| {
        let mut scope = Scope::default();
        let last = table.rsplit('.').next().unwrap_or(table);
        let own = BTreeSet::from([table.clone()]);
        scope.tables.insert(last.to_owned(), own);
        let _ = expr.visit(&mut scope);
        wrong(schema, &scope, |span| place(path, span))
    });
    all.collect()
}

/// Queries in the texts of the code.
pub fn in_code(
    schema: &Schema,
    language: Language,
    files: &[(Arc<Path>, String)],
    only_writes: bool,
    maybes: &mut Vec<Finding>,
) -> (Vec<(String, Finding)>, Coverage) {
    let unsure = changed(schema, files);
    let migrations = files
        .iter()
        .filter(|(path, _)| !schema.is_followed && is_migration(path));
    let known = Known {
        schema,
        unsure: &unsure,
        migrations: migrations.map(|(_, text)| text.to_lowercase()).collect(),
    };
    let (mut found, mut coverage) = (Vec::new(), Coverage::default());
    for (path, text) in files {
        let ignores = Ignores::new(path, text);
        maybes.retain(|one| !ignores.hides(path, one));
        // A migration in code runs with the schema of its time.
        if is_migration(path) {
            continue;
        }
        // Most files have no SQL, and are not read again.
        let lower = text.to_lowercase();
        if !VERBS.iter().any(|verb| lower.contains(verb)) {
            continue;
        }
        for text in texts(language, File { path, text }) {
            let start = text.pieces.first().map_or(0, |piece| piece.start.line);
            let mut all = in_text(&known, &text, (language, only_writes), &mut coverage);
            let unsure = all.iter_mut().filter(|(_, one)| one.kind == Kind::Maybe);
            for (_, label) in unsure.filter_map(|(_, one)| one.places.first_mut()) {
                *label = "this can fail".to_owned();
            }
            all.retain(|(_, one)| {
                let line = one.places.first().map_or(start, |(place, _)| place.line);
                let is_ignored = one
                    .rule
                    .is_some_and(|rule| ignores.has(rule, [line, start]));
                !is_ignored && !(only_writes && one.kind == Kind::Maybe)
            });
            found.extend(all);
        }
        if !only_writes {
            found.extend(ignores.unused().map(|one| (String::new(), one)));
        }
    }
    (found, coverage)
}

/// Whether a folder or the file has the name of another database, as in `store/cassandra/orders.go`.
fn is_for_another(database: Database, path: &Path) -> bool {
    let kinds: &[(&str, bool)] = &[
        ("postgres", database.is_postgres()),
        ("postgresql", database.is_postgres()),
        ("pg", database.is_postgres()),
        ("mysql", database.is_mysql()),
        ("mariadb", database.is_mysql()),
        ("sqlite", database == Database::Sqlite),
        ("sqlite3", database == Database::Sqlite),
        ("cassandra", false),
        ("clickhouse", false),
        ("mssql", false),
        ("sqlserver", false),
        ("oracle", false),
        ("duckdb", false),
        ("snowflake", false),
        ("bigquery", false),
        ("salesforce", false),
    ];
    let text = path.to_string_lossy().to_lowercase();
    let words: BTreeSet<_> = text.split(|c: char| !c.is_alphanumeric()).collect();
    let mut named = kinds
        .iter()
        .filter(|(name, _)| words.contains(name))
        .peekable();
    named.peek().is_some() && named.all(|(_, is_own)| !is_own)
}

fn is_migration(path: &Path) -> bool {
    let mut folders = path
        .iter()
        .map(|part| part.to_string_lossy().to_lowercase());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Flyway runs `V22_1__MoveOrders.java`.
    let version = name.split_once("__").map_or("", |(version, _)| version);
    let version = version.strip_prefix(['V', 'R', 'U']);
    folders.any(|one| one.starts_with("migration"))
        || version.is_some_and(|one| one.chars().all(|c| c.is_ascii_digit() || "._".contains(c)))
}

/// The tables in files that create or change tables. Their columns are not only in the SQL files.
fn changed(schema: &Schema, files: &[(Arc<Path>, String)]) -> BTreeSet<String> {
    // Migrations in code lead to the tables in a dump too.
    let files = files
        .iter()
        .filter(|(path, _)| schema.is_followed || !is_migration(path));
    let texts = files.map(|(_, text)| text.to_lowercase());
    // jOOQ and others write `alterTable("orders").addColumn(...)`.
    let changes = [
        "alter table",
        "create table",
        "create unique index",
        "altertable(",
        "createtable(",
    ];
    let texts = texts.filter(|text| changes.iter().any(|one| text.contains(one)));
    let found = texts.flat_map(|text| {
        let words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
        let words: BTreeSet<_> = words.collect();
        let last = |name: &str| words.contains(name.rsplit('.').next().unwrap_or(name));
        let names = schema.tables.keys().chain(schema.dropped.tables.keys());
        let names = names.filter(|name| last(name));
        names.cloned().collect::<Vec<_>>()
    });
    found.collect()
}

const VERBS: &[&str] = &["select", "insert", "update", "delete", "with", "replace"];

fn in_text(
    known: &Known<'_>,
    text: &Text,
    (language, only_writes): (Language, bool),
    coverage: &mut Coverage,
) -> Vec<(String, Finding)> {
    let schema = known.schema;
    let first = text.sql.split_whitespace().next().unwrap_or_default();
    let Some(start) = text.pieces.first().map(|piece| &piece.start) else {
        return Vec::new();
    };
    if !VERBS.contains(&first.to_lowercase().as_str()) {
        return Vec::new();
    }
    let at = |span: Span| text.place(span).unwrap_or_else(|| start.clone());
    let mut skip = |why: &'static str| {
        if is_sql(&text.sql) {
            coverage.skipped.push((why, start.clone()));
        }
    };
    let Ok(tokens) = schema.database.tokens(&text.sql) else {
        skip(if text.is_part { PARTS } else { UNREAD });
        return Vec::new();
    };
    let filled = filled(schema.database, &tokens);
    let is_part = text.is_part || filled.has_rest;
    // Of the drivers of Python, only the one for SQLite takes `?`, and it takes neither `%s` nor `$1`.
    let is_foreign = match schema.database {
        Database::Sqlite => filled.has_dollars || filled.has_percents,
        database => filled.has_dollars && database.is_mysql() || filled.has_questions,
    };
    let is_other =
        language == Language::Python && is_foreign || is_for_another(schema.database, &start.path);
    let is_whole = !is_part && !is_other;
    let (mut is_read, mut is_ours) = (true, false);
    let mut found = Vec::new();
    for tokens in filled.tokens.split(|token| token.token == Token::SemiColon) {
        if tokens
            .iter()
            .all(|one| matches!(one.token, Token::Whitespace(_)))
        {
            continue;
        }
        // The parser takes some of these words as names, so this comes first.
        let is_checked = is_whole && !only_writes;
        if let Some(one) = is_checked.then(|| unreadable(known, tokens, at)).flatten() {
            is_ours = true;
            found.push(one);
            continue;
        }
        let Ok(statement) = schema.database.parse(tokens) else {
            is_read = false;
            continue;
        };
        // One `{}` can be a list of values.
        if filled.has_values && !is_even(&statement) {
            is_read = false;
            continue;
        }
        let mut scope = scope(&statement);
        let mut tables = scope
            .tables
            .values()
            .flatten()
            .chain(scope.relations.keys());
        is_ours |= tables.any(|name| table_of(schema, name).is_some());
        if only_writes {
            scope.used.truncate(scope.written);
            scope.nulls.clear();
        }
        found.extend(wrong(schema, &scope, at));
        if !is_whole {
            continue;
        }
        let named = match only_writes {
            true => scope.writes,
            false => scope.named.len(),
        };
        found.extend(gone(known, &scope, &text.sql, named, at));
        found.extend(dropped(known, &scope, at));
        if !only_writes && !text.is_inner {
            let owner = unnamed_owner(known, &scope, at).map(|(name, mut one)| {
                // Otherwise it can be a part of a larger query, which has the table.
                if !text.is_run {
                    one.kind = Kind::Maybe;
                }
                (name, one)
            });
            found.extend(owner);
        }
        found.extend(refused(known, &scope, &statement, at));
        if let Statement::Insert(insert) = &statement {
            found.extend(left_out(known, insert, at));
            found.extend(unmatched(known, insert, at));
            found.extend(uneven(known, insert, at));
        }
    }
    match (is_other, is_part, is_read, is_ours) {
        (true, ..) => skip("for another database"),
        (_, true, ..) => skip(PARTS),
        (_, _, false, _) => skip(UNREAD),
        (_, _, _, false) => skip("about tables that are not in the SQL files"),
        _ => coverage.checked += 1,
    }
    found
}

const PARTS: &str = "put together from parts";

const UNREAD: &str = "not known to the parser";

/// Whether every row of an `INSERT` has as many values as columns.
fn is_even(statement: &Statement) -> bool {
    let Statement::Insert(insert) = statement else {
        return true;
    };
    match insert.source.as_ref().map(|query| &*query.body) {
        Some(SetExpr::Values(rows)) => {
            let mut rows = rows.rows.iter();
            rows.all(|row| row.content.len() == insert.columns.len())
        }
        _ => true,
    }
}
