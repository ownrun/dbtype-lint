//! What can be wrong in one statement. Each function here finds one kind of mistake.

use std::collections::{BTreeMap, BTreeSet};

use sqlparser::ast::{
    AssignmentTarget, ConflictTarget, Expr, Insert, OnInsert, SetExpr, Spanned as _, Statement,
    TableObject, Value,
};
use sqlparser::tokenizer::{Span, Token, TokenWithSpan};

use crate::Values;
use crate::queries::broken::broken;
use crate::queries::scope::{Scope, column_of, null, table_of, tables_of};
use crate::report::{Finding, Kind, Place};
use crate::sql::migrations::last;
use crate::sql::{Schema, key};

/// What the new row or the query names, next to what the tables have.
pub(super) struct Known<'a> {
    pub(super) schema: &'a Schema,
    /// The code itself creates or changes them, so the SQL files do not say all.
    pub(super) unsure: &'a BTreeSet<String>,
    /// Migrations in code, next to an SQL file. Nobody can tell which of them the file has already.
    pub(super) migrations: Vec<String>,
}

impl Known<'_> {
    /// Whether a migration in code names the column and has one of these texts.
    fn is_changed(&self, column: &str, changes: &[&str]) -> bool {
        self.migrations.iter().any(|text| {
            let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
            changes.iter().any(|one| text.contains(one)) && words.any(|word| word == column)
        })
    }

    /// The table, if all of its columns are known.
    fn table(&self, name: &str) -> Option<&String> {
        let table = table_of(self.schema, name)?;
        let is_sure = self.schema.tables[table] && !self.unsure.contains(table);
        is_sure.then_some(table)
    }
}

/// A column that is not in its table, so that the statement always fails. With several, the statement
/// can be for another database that has a table of the same name. Without one that is there, it is.
pub(super) fn gone(
    known: &Known<'_>,
    scope: &Scope,
    sql: &str,
    named: usize,
    place: impl Fn(Span) -> Place,
) -> Option<(String, Finding)> {
    let mut missing = BTreeMap::new();
    let mut has_known = false;
    for (at, expr) in scope.named.iter().enumerate() {
        let Some((tables, column)) = tables_of(scope, sql, expr) else {
            continue;
        };
        // MySQL and SQLite can take "new" as a text.
        if column.quote_style == Some('"') && !known.schema.database.is_postgres() {
            continue;
        }
        let name = column.value.to_lowercase();
        let tables = tables.iter().map(|table| known.table(table));
        let tables = tables.collect::<Option<Vec<_>>>()?;
        let has = |table: &&String| {
            let items = &known.schema.items;
            items.contains_key(&format!("{table}.{name}"))
        };
        if tables.iter().any(has) {
            has_known = true;
        } else {
            missing.entry(name).or_insert((at, tables, column));
        }
    }
    let (name, (at, tables, column)) = missing.pop_first()?;
    if scope.has_others || !has_known || at >= named {
        return None;
    }
    let is_sure = missing.is_empty() && !known.is_changed(&name, &[""]);
    let title = match &tables[..] {
        [table] => format!("the table {table} has no column `{name}`, which this SQL names"),
        _ => format!("no table of this SQL has the column `{name}`"),
    };
    let finding = Finding {
        kind: if is_sure { Kind::Differ } else { Kind::Maybe },
        rule: Some("unknown-column"),
        title,
        places: vec![(place(column.span), "this always fails".to_owned())],
        notes: Vec::new(),
    };
    Some((format!("{}.{name}", tables.first()?), finding))
}

/// Columns that need a value and that an `INSERT` does not name.
pub(super) fn left_out(
    known: &Known<'_>,
    insert: &Insert,
    place: impl Fn(Span) -> Place,
) -> Vec<(String, Finding)> {
    let TableObject::TableName(name) = &insert.table else {
        return Vec::new();
    };
    let schema = known.schema;
    // `INSERT IGNORE` and `INSERT OR IGNORE` do not fail.
    if insert.ignore || insert.or.is_some() {
        return Vec::new();
    }
    let Some(table) = known.table(&key(name)) else {
        return Vec::new();
    };
    let last = |name: &str| name.rsplit('.').next().unwrap_or(name).to_owned();
    if schema.triggered.contains(&last(table)) {
        return Vec::new();
    }
    let targets = insert
        .assignments
        .iter()
        .filter_map(|one| match &one.target {
            AssignmentTarget::ColumnName(name) => Some(name),
            AssignmentTarget::Tuple(_) => None,
        });
    let given = insert
        .columns
        .iter()
        .chain(targets)
        .map(|name| last(&key(name)));
    let given: BTreeSet<_> = given.collect();
    let prefix = format!("{table}.");
    let has = |own: &String| schema.items.contains_key(&format!("{prefix}{own}"));
    if given.is_empty() || !given.iter().all(has) {
        return Vec::new();
    }
    let needed = schema.items.iter().filter(|(name, item)| {
        let own = name.strip_prefix(&prefix);
        own.is_some_and(|own| !given.contains(own))
            && item.takes_null == Some(false)
            && item.default.is_none()
            && !item.is_filled
            && item.doubt.is_none()
            && !schema.has_default(item)
            && own.is_some_and(|own| !known.is_changed(own, NULLABLE))
    });
    let needed = needed.map(|(name, item)| {
        let finding = Finding {
            kind: Kind::Differ,
            rule: Some("missing-value"),
            title: format!("an INSERT leaves out {name}, which needs a value"),
            places: vec![
                (place(name_span(insert)), "this always fails".to_owned()),
                (
                    item.place.clone(),
                    "this column is `NOT NULL` and has no default".to_owned(),
                ),
            ],
            notes: Vec::new(),
        };
        (name.clone(), finding)
    });
    needed.collect()
}

/// `ON CONFLICT (email)` without a key or a unique index for exactly these columns.
pub(super) fn unmatched(
    known: &Known<'_>,
    insert: &Insert,
    place: impl Fn(Span) -> Place,
) -> Option<(String, Finding)> {
    let (TableObject::TableName(name), Some(OnInsert::OnConflict(conflict))) =
        (&insert.table, &insert.on)
    else {
        return None;
    };
    let table = known.table(&key(name))?;
    let (columns, predicate) = match conflict.conflict_target.as_ref()? {
        ConflictTarget::Columns { columns, predicate } => (columns, predicate),
        ConflictTarget::OnConstraint(rule) => {
            let own = key(rule);
            let uniques = &known.schema.uniques;
            if uniques.has_rule(table, &own) || known.is_changed(&own, &[""]) {
                return None;
            }
            let finding = Finding {
                kind: Kind::Differ,
                rule: Some("conflict-key"),
                title: format!("`ON CONFLICT ON CONSTRAINT {own}`, but {table} has no such key"),
                places: vec![(place(rule.span()), "this always fails".to_owned())],
                notes: Vec::new(),
            };
            return Some((format!("{table}.{own}"), finding));
        }
    };
    let named: BTreeSet<_> = columns.iter().map(|one| one.value.to_lowercase()).collect();
    let items = &known.schema.items;
    let is_clear = named.iter().all(|one| {
        items.contains_key(&format!("{table}.{one}"))
            && !known.is_changed(one, &["unique", "primary"])
    });
    let uniques = &known.schema.uniques;
    if !is_clear || uniques.has(table, &named, predicate.is_some()) {
        return None;
    }
    let list = columns.iter().map(|one| one.value.as_str());
    let list = list.collect::<Vec<_>>().join(", ");
    let notes = uniques.has(table, &named, true).then(|| {
        "a unique index has these columns and a condition, so `ON CONFLICT` needs its `WHERE` too"
            .to_owned()
    });
    let finding = Finding {
        kind: Kind::Differ,
        rule: Some("conflict-key"),
        title: format!("`ON CONFLICT ({list})` needs a unique index of {table} on these columns"),
        places: vec![(place(columns.first()?.span), "this always fails".to_owned())],
        notes: notes.into_iter().collect(),
    };
    Some((format!("{table}.{list}"), finding))
}

/// NULL for a column that refuses it, and a value for a column that only the database fills.
pub(super) fn refused(
    known: &Known<'_>,
    scope: &Scope,
    statement: &Statement,
    place: impl Fn(Span) -> Place,
) -> Vec<(String, Finding)> {
    let schema = known.schema;
    let is_forced = match statement {
        Statement::Insert(insert) if insert.ignore || insert.or.is_some() => return Vec::new(),
        Statement::Insert(insert) => insert.overriding.is_some(),
        _ => false,
    };
    let written = scope.used[..scope.written].iter();
    let found = written.filter_map(|(column, value)| {
        let name = column_of(schema, scope, column)?;
        let (table, own) = name.rsplit_once('.')?;
        known.table(table)?;
        let item = &schema.items[&name];
        let is_default = value.to_string().eq_ignore_ascii_case("default");
        let is_null = null(value).is_some()
            && item.takes_null == Some(false)
            && !item.is_filled
            && !schema.triggered.contains(last(table));
        let (title, note) = if item.is_computed && !is_forced && !is_default {
            let title = format!("this SQL writes {name}, which only the database can fill");
            (title, "this column is `GENERATED ALWAYS`")
        } else if is_null {
            let title = format!("this SQL writes NULL to {name}, which refuses it");
            (title, "this column is `NOT NULL`")
        } else {
            return None;
        };
        if item.doubt.is_some() || known.is_changed(own, &["null", "generated", "identity"]) {
            return None;
        }
        let at = null(value).unwrap_or_else(|| column.span());
        let finding = Finding {
            kind: Kind::Differ,
            rule: Some("refused-value"),
            title,
            places: vec![
                (place(at), "this always fails".to_owned()),
                (item.place.clone(), note.to_owned()),
            ],
            notes: Vec::new(),
        };
        Some((name, finding))
    });
    found.collect()
}

/// `orders.total` in a query that does not read `orders`, or that calls it something else.
pub(super) fn unnamed_owner(
    known: &Known<'_>,
    scope: &Scope,
    place: impl Fn(Span) -> Place,
) -> Option<(String, Finding)> {
    /// The rows of triggers and of `ON CONFLICT`.
    const ROWS: &[&str] = &["excluded", "new", "old", "inserted", "deleted"];
    if scope.is_odd || scope.relations.is_empty() {
        return None;
    }
    let (owner, column) = scope.owners.iter().find(|(owner, _)| {
        let name = owner.value.to_lowercase();
        let is_name = name.starts_with(|c: char| c.is_alphabetic() || c == '_');
        is_name
            && !ROWS.contains(&name.as_str())
            && !scope.tables.contains_key(&name)
            && !scope.sources.contains(&name)
    })?;
    // Without a table of the schema, the text can be in another language.
    let mut names = scope.relations.keys().map(String::as_str);
    let own = owner.value.to_lowercase();
    let is_ours = table_of(known.schema, &own).is_some()
        || names.any(|name| table_of(known.schema, name).is_some());
    if !is_ours {
        return None;
    }
    let mut tables = scope.tables.iter();
    let renamed = tables.find(|(_, all)| all.iter().any(|name| last(name) == own));
    let why = match renamed {
        Some((alias, _)) => format!("calls the table {alias}"),
        None => format!("reads nothing called {own}"),
    };
    let finding = Finding {
        kind: Kind::Differ,
        rule: Some("unread-table"),
        title: format!("this SQL names `{owner}.{column}`, but {why}"),
        places: vec![(place(owner.span), "this always fails".to_owned())],
        notes: Vec::new(),
    };
    Some((format!("{own}.{}", column.value.to_lowercase()), finding))
}

/// `JOIN ON orders`, in a text that names a table of the schema.
pub(super) fn unreadable(
    known: &Known<'_>,
    tokens: &[TokenWithSpan],
    place: impl Fn(Span) -> Place,
) -> Option<(String, Finding)> {
    let words = tokens.iter().filter_map(|one| match &one.token {
        Token::Word(word) => Some(word.value.to_lowercase()),
        _ => None,
    });
    let table = words
        .into_iter()
        .find_map(|word| table_of(known.schema, &word))?;
    let (first, second) = broken(known.schema.database, tokens)?;
    let finding = Finding {
        kind: Kind::Differ,
        rule: Some("broken-sql"),
        title: format!(
            "no database can read this SQL: `{}` comes right after `{}`",
            second.token, first.token
        ),
        places: vec![(place(second.span), "this always fails".to_owned())],
        notes: Vec::new(),
    };
    Some((table.clone(), finding))
}

/// Tables that a migration dropped or renamed.
pub(super) fn dropped(
    known: &Known<'_>,
    scope: &Scope,
    place: impl Fn(Span) -> Place,
) -> Vec<(String, Finding)> {
    let schema = known.schema;
    let found = scope.relations.iter().filter_map(|(name, span)| {
        let (end, new) = schema.dropped.tables.get(name)?;
        // Another schema can have a table of this name.
        let is_there = scope.with.contains(name)
            || known.unsure.contains(name)
            || schema.tables.keys().any(|one| last(one) == last(name));
        if is_there {
            return None;
        }
        let title = match new {
            Some(new) => format!("this SQL names the table {name}, which is now {new}"),
            None => format!("this SQL names the table {name}, which a migration drops"),
        };
        let finding = Finding {
            kind: Kind::Differ,
            rule: Some("dropped-table"),
            title,
            places: vec![
                (place(*span), "this always fails".to_owned()),
                (end.clone(), "no later migration makes it again".to_owned()),
            ],
            notes: Vec::new(),
        };
        Some((name.clone(), finding))
    });
    found.collect()
}

/// An `INSERT` with more columns than values, or the other way around.
pub(super) fn uneven(
    known: &Known<'_>,
    insert: &Insert,
    place: impl Fn(Span) -> Place,
) -> Option<(String, Finding)> {
    let TableObject::TableName(name) = &insert.table else {
        return None;
    };
    let table = known.table(&key(name))?;
    let SetExpr::Values(rows) = &*insert.source.as_ref()?.body else {
        return None;
    };
    // Some libraries write a whole list in place of `(?)`.
    let is_list = |row: &[Expr]| matches!(row, [Expr::Value(one)] if matches!(one.value, Value::Placeholder(_)));
    let count = insert.columns.len();
    let mut rows = rows.rows.iter().map(|row| &row.content[..]);
    let row = rows.find(|row| count > 0 && row.len() != count && !is_list(row))?;
    let finding = Finding {
        kind: Kind::Differ,
        rule: Some("value-count"),
        title: format!(
            "an INSERT into {table} names {count} columns and has {} values",
            row.len()
        ),
        places: vec![(place(name.span()), "this always fails".to_owned())],
        notes: Vec::new(),
    };
    Some((table.clone(), finding))
}

/// What makes a column take NULL or gives it a default, in SQL and in jOOQ.
const NULLABLE: &[&str] = &[
    "drop not null",
    "dropnotnull",
    "set default",
    "setdefault",
    "modify",
];

fn name_span(insert: &Insert) -> Span {
    match &insert.table {
        TableObject::TableName(name) => name.span(),
        _ => Span::empty(),
    }
}

/// The text of `'new'`, also in `'new'::status`.
fn literal(expr: &Expr) -> Option<(&str, Span)> {
    match expr {
        Expr::Cast { expr, .. } | Expr::Nested(expr) => literal(expr),
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => Some((text, value.span)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the column can hold the text. If that is not clear, it can.
fn can_hold(schema: &Schema, name: &str, text: &str) -> bool {
    let Some(item) = schema.items.get(name).filter(|item| !item.is_array) else {
        return true;
    };
    // `note <> ''` is only careful.
    if text.is_empty() {
        return true;
    }
    let Ok(Values::Text(rule)) = schema.values(item) else {
        return true;
    };
    if item.collation.ignores_capitals {
        let rule = rule.without_capitals();
        return rule.accepts(&text.to_lowercase()) || rule.accepts(&text.to_uppercase());
    }
    rule.accepts(text)
}

pub(super) fn wrong(
    schema: &Schema,
    scope: &Scope,
    place: impl Fn(Span) -> Place,
) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    for (at, (column, value)) in scope.used.iter().enumerate() {
        let Some((text, span)) = literal(value) else {
            continue;
        };
        let Some(name) = column_of(schema, scope, column) else {
            continue;
        };
        if can_hold(schema, &name, text) {
            continue;
        }
        let item = &schema.items[&name];
        let finding = Finding {
            kind: Kind::Differ,
            rule: Some("impossible-value"),
            title: format!("{name} can never hold `{text}`"),
            places: vec![
                (
                    place(span),
                    match at < scope.written {
                        true => "this SQL writes the value".to_owned(),
                        false => "this SQL compares with the value".to_owned(),
                    },
                ),
                (item.place.clone(), "the SQL column".to_owned()),
            ],
            notes: Vec::new(),
        };
        found.push((name, finding));
    }
    let nulls = scope.nulls.iter();
    let nulls = nulls.filter_map(|(column, at)| Some((column_of(schema, scope, column)?, *at)));
    let (names, spans): (Vec<_>, Vec<_>) = nulls.unzip();
    if let Some(first) = names.first() {
        let hint = |at| (place(at), "write `IS NULL` or `IS NOT NULL`".to_owned());
        let finding = Finding {
            kind: Kind::Differ,
            rule: Some("null-comparison"),
            title: format!(
                "this SQL compares {} with NULL, which is never true",
                names.join(", ")
            ),
            places: spans.into_iter().map(hint).collect(),
            notes: Vec::new(),
        };
        found.push((first.clone(), finding));
    }
    found
}
