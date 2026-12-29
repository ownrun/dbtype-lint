//! Values that SQL compares with a column, or writes to it, and that the column can never hold: in
//! the queries of the code, in partial indexes and in rules over several columns. Also SQL that always
//! fails.

mod broken;
mod filled;
pub mod ignore;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens as _;
use sqlparser::ast::{
    Assignment, AssignmentTarget, BinaryOperator, ConflictTarget, Expr, Ident, InTarget, Insert,
    ObjectName, OnConflictAction, OnInsert, Query, Select, SelectItem, SetExpr, Spanned as _,
    Statement, TableFactor, TableObject, Value, Visit as _, Visitor,
};
use sqlparser::tokenizer::{Location, Span, Token, TokenWithSpan};
use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, children, unescaped};
use crate::java;
use crate::queries::broken::broken;
use crate::queries::filled::filled;
use crate::queries::ignore::Ignores;
use crate::report::{Finding, Kind, Place};
use crate::sql::database::Database;
use crate::sql::migrations::{known, last};
use crate::sql::{Schema, key, place};

/// One literal of the code.
struct Piece {
    /// Its first character in the whole text.
    at: Location,
    start: Place,
    /// Lines and columns are the same in the file. Escapes can move them.
    is_exact: bool,
}

/// A text with SQL.
struct Text {
    sql: String,
    /// More than one for `"SELECT id " + "FROM orders"`.
    pieces: Vec<Piece>,
    /// The code adds more to it.
    is_part: bool,
    /// The code gives it to `query(...)` or the like as it is.
    is_run: bool,
}

impl Text {
    fn place(&self, span: Span) -> Option<Place> {
        let mut before = self.pieces.iter().rev();
        let piece = before
            .find(|piece| piece.at <= span.start)
            .or(self.pieces.first())?;
        let start = &piece.start;
        if !piece.is_exact {
            return Some(start.clone());
        }
        let moved = |at: Location| match at.line.saturating_sub(piece.at.line) {
            0 => Location::new(
                start.line as u64,
                (start.column as u64 + at.column).saturating_sub(piece.at.column),
            ),
            lines => Location::new(start.line as u64 + lines, at.column),
        };
        Some(place(
            &start.path,
            Span::new(moved(span.start), moved(span.end)),
        ))
    }
}

/// How much of the SQL in the code was checked.
#[derive(Debug, Default)]
pub struct Coverage {
    pub checked: usize,
    /// Why, and where.
    pub skipped: Vec<(&'static str, Place)>,
}

/// Whether a text that nobody can read is SQL at all, and not something like `Select a color`.
fn is_sql(text: &str) -> bool {
    let is_heading = |word: &str| {
        let mut chars = word.chars();
        chars.next().is_some_and(char::is_uppercase) && chars.all(char::is_lowercase)
    };
    if text.split_whitespace().next().is_none_or(is_heading) {
        return false;
    }
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split_whitespace().collect();
    let is_verb = match words[..] {
        ["select" | "with", ..] => words.contains(&"from"),
        ["insert", next, ..] => ["into", "ignore", "or"].contains(&next),
        ["replace", next, ..] => next == "into",
        ["update", ..] => words.contains(&"set"),
        ["delete", next, ..] => next == "from",
        _ => false,
    };
    is_verb && text.contains(['=', '(', '*', '?', '$', '_', '{', '%'])
}

/// The tables that a statement names.
#[derive(Default)]
struct Scope {
    /// By alias, or by the last part of the name.
    tables: BTreeMap<String, BTreeSet<String>>,
    /// Other sources of columns: queries, functions and tables that are not in the files.
    has_others: bool,
    used: Vec<(Expr, Expr)>,
    /// Columns that are compared with NULL, and where.
    nulls: Vec<(Expr, Span)>,
    /// How many of `used` write the value. They come first.
    written: usize,
    /// Every column that the statement names. Those that it writes come first.
    named: Vec<Expr>,
    writes: usize,
    /// Tables that `WITH` makes.
    with: BTreeSet<String>,
    /// The names before a column, as in `orders.total`.
    owners: Vec<(Ident, Ident)>,
    /// Names that such an owner can have, besides those in `tables`.
    sources: BTreeSet<String>,
    /// A source whose name is not known.
    is_odd: bool,
    /// All tables, also those in subqueries.
    relations: BTreeMap<String, Span>,
    /// Names that `SELECT` gives, as in `count(*) AS total`.
    made: BTreeSet<String>,
}

impl Scope {
    fn add(&mut self, name: &ObjectName, alias: Option<&str>) {
        let name = key(name);
        let last = name.rsplit('.').next().unwrap_or(&name).to_owned();
        let own = alias.map_or(last, str::to_lowercase);
        self.tables.entry(own).or_default().insert(name);
    }

    fn assign(&mut self, all: &[Assignment]) {
        for one in all {
            if let AssignmentTarget::ColumnName(name) = &one.target {
                let parts = name.0.iter().filter_map(|part| part.as_ident().cloned());
                let column = Expr::CompoundIdentifier(parts.collect());
                self.named.push(column.clone());
                self.used.push((column, one.value.clone()));
            }
        }
    }
}

impl Visitor for Scope {
    type Break = ();

    fn pre_visit_statement(&mut self, statement: &Statement) -> ControlFlow<()> {
        // Also an `INSERT` in `WITH`.
        if let Statement::Insert(insert) = statement {
            let own = insert.table_alias.iter().map(|one| one.alias.to_string());
            let row = insert.insert_alias.iter();
            let row = row.map(|one| one.row_alias.to_string());
            let names = own.chain(row).map(|name| name.to_lowercase());
            self.sources.extend(names);
            if let TableObject::TableName(name) = &insert.table {
                self.sources.insert(last(&known(name)).to_owned());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.has_others |= query.with.is_some();
        let tables = query.with.iter().flat_map(|with| &with.cte_tables);
        let names = tables.map(|one| one.alias.name.value.to_lowercase());
        self.with.extend(names);
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<()> {
        self.relations.entry(known(name)).or_insert(name.span());
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<()> {
        let names = select.projection.iter().filter_map(|item| match item {
            SelectItem::ExprWithAlias { alias, .. } => Some(alias.value.to_lowercase()),
            _ => None,
        });
        self.made.extend(names);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, table: &TableFactor) -> ControlFlow<()> {
        match table {
            TableFactor::Table {
                name,
                alias,
                args: None,
                ..
            } => self.add(name, alias.as_ref().map(|alias| alias.name.value.as_str())),
            TableFactor::Table { name, alias, .. } => {
                self.has_others = true;
                let own = alias.as_ref().map(|alias| alias.name.value.to_lowercase());
                self.sources
                    .insert(own.unwrap_or_else(|| last(&known(name)).to_owned()));
            }
            TableFactor::Derived { alias, .. } => {
                self.has_others = true;
                let own = alias.iter().map(|alias| alias.name.value.to_lowercase());
                self.sources.extend(own);
            }
            TableFactor::NestedJoin { alias: None, .. } => self.has_others = true,
            _ => {
                self.has_others = true;
                self.is_odd = true;
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                self.named.push(expr.clone());
                if let Expr::CompoundIdentifier(parts) = expr
                    && let [owner, column] = &parts[..]
                {
                    self.owners.push((owner.clone(), column.clone()));
                }
            }
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq | BinaryOperator::NotEq,
                right,
            } => {
                for (one, other) in [(left, right), (right, left)] {
                    self.used.push(((**one).clone(), (**other).clone()));
                    if let Some(span) = null(other) {
                        self.nulls.push(((**one).clone(), span));
                    }
                }
            }
            Expr::In {
                expr,
                target: InTarget::List(list),
                ..
            } => {
                let pairs = list.iter().map(|one| ((**expr).clone(), one.clone()));
                self.used.extend(pairs);
            }
            // pg_dump writes IN like this.
            Expr::AnyOp {
                left,
                compare_op: BinaryOperator::Eq,
                right,
                ..
            }
            | Expr::AllOp {
                left,
                compare_op: BinaryOperator::NotEq,
                right,
            } => {
                let mut list = &**right;
                while let Expr::Cast { expr, .. } | Expr::Nested(expr) = list {
                    list = expr;
                }
                if let Expr::Array(list) = list {
                    let pairs = list.elem.iter().map(|one| ((**left).clone(), one.clone()));
                    self.used.extend(pairs);
                }
            }
            Expr::Case {
                operand: Some(operand),
                conditions,
                ..
            } => {
                let pairs = conditions.iter();
                let pairs = pairs.map(|one| ((**operand).clone(), one.condition.clone()));
                self.used.extend(pairs);
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

fn scope(statement: &Statement) -> Scope {
    let mut scope = Scope::default();
    match statement {
        Statement::Insert(insert) => {
            let TableObject::TableName(table) = &insert.table else {
                return scope;
            };
            scope.add(table, None);
            scope.assign(&insert.assignments);
            match &insert.on {
                Some(OnInsert::DuplicateKeyUpdate(all)) => scope.assign(all),
                Some(OnInsert::OnConflict(conflict)) => {
                    if let OnConflictAction::DoUpdate(update) = &conflict.action {
                        scope.assign(&update.assignments);
                    }
                }
                _ => {}
            }
            let table = table.0.last().and_then(|part| part.as_ident());
            let columns = insert.columns.iter().filter_map(|column| {
                let column = column.0.last()?.as_ident()?;
                Some(Expr::CompoundIdentifier(vec![
                    table?.clone(),
                    column.clone(),
                ]))
            });
            scope.named.extend(columns);
            let source = insert.source.as_ref().map(|query| &*query.body);
            if let Some(SetExpr::Values(rows)) = source {
                for row in &rows.rows {
                    let pairs = insert.columns.iter().zip(row.content.iter());
                    let pairs = pairs.filter_map(|(column, value)| {
                        let column = column.0.last()?.as_ident()?;
                        Some((Expr::Identifier(column.clone()), value.clone()))
                    });
                    scope.used.extend(pairs);
                }
            }
        }
        Statement::Update(update) => scope.assign(&update.assignments),
        _ => {}
    }
    scope.written = scope.used.len();
    scope.writes = scope.named.len();
    let _ = statement.visit(&mut scope);
    scope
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

fn null(expr: &Expr) -> Option<Span> {
    match expr {
        Expr::Cast { expr, .. } | Expr::Nested(expr) => null(expr),
        Expr::Value(value) if value.value == Value::Null => Some(value.span),
        _ => None,
    }
}

/// The table in the schema, if it is only one.
fn table_of<'a>(schema: &'a Schema, table: &str) -> Option<&'a String> {
    let mut all = schema.tables.keys().filter(|name| {
        *name == table
            || name.rsplit('.').next() == Some(table)
            || table.strip_prefix("public.") == Some(name)
    });
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// What the new row or the query names, next to what the tables have.
struct Known<'a> {
    schema: &'a Schema,
    /// The code itself creates or changes them, so the SQL files do not say all.
    unsure: &'a BTreeSet<String>,
    /// Migrations in code, next to an SQL file. Nobody can tell which of them the file has already.
    migrations: Vec<String>,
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

/// The tables that a name can be about, and the name of the column. Nothing if it is no column.
fn tables_of<'a>(scope: &'a Scope, sql: &str, expr: &Expr) -> Option<(Vec<&'a String>, Ident)> {
    /// Every table has them.
    const HIDDEN: &[&str] = &[
        "ctid", "xmin", "xmax", "cmin", "cmax", "tableoid", "oid", "rowid", "_rowid_",
    ];
    /// They are no columns.
    const OTHER: &[&str] = &[
        "default",
        "user",
        "true",
        "false",
        "null",
        "case",
        "not",
        "microsecond",
        "second",
        "minute",
        "hour",
        "day",
        "week",
        "month",
        "quarter",
        "year",
    ];
    let parts = match expr {
        Expr::Identifier(one) => std::slice::from_ref(one),
        Expr::CompoundIdentifier(parts) => &parts[..],
        _ => return None,
    };
    let (column, owner) = parts.split_last()?;
    let name = column.value.to_lowercase();
    // `$1` and `:name` are parameters.
    let is_name = name.starts_with(|c: char| c.is_alphabetic() || c == '_');
    if !is_name || HIDDEN.contains(&name.as_str()) {
        return None;
    }
    if let Some(owner) = owner.last() {
        // `(address).city`, `NEW.status` and others are not in it.
        let tables = scope.tables.get(&owner.value.to_lowercase())?;
        return Some((tables.iter().collect(), column.clone()));
    }
    // A parameter such as `@name`, the name of an argument, or a whole row.
    let is_other = OTHER.contains(&name.as_str())
        || scope.made.contains(&name)
        || scope.tables.contains_key(&name)
        || sql.contains(&format!("@{}", column.value))
        || sql.contains(&format!("{} =>", column.value));
    (!is_other).then(|| (scope.tables.values().flatten().collect(), column.clone()))
}

/// A column that is not in its table, so that the statement always fails. With several, the statement
/// can be for another database that has a table of the same name. Without one that is there, it is.
fn gone(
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
fn left_out(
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
fn unmatched(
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
fn refused(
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
fn unnamed_owner(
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
fn unreadable(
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
fn dropped(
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
fn uneven(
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

/// The column in the schema. Nothing if it could be another one.
fn column_of(schema: &Schema, scope: &Scope, expr: &Expr) -> Option<String> {
    let known = |table: &str| table_of(schema, table);
    let parts = match expr {
        Expr::Nested(inner) => return column_of(schema, scope, inner),
        Expr::Identifier(one) => std::slice::from_ref(one),
        Expr::CompoundIdentifier(parts) => &parts[..],
        _ => return None,
    };
    let (column, owner) = parts.split_last()?;
    let column = column.value.to_lowercase();
    if let Some(owner) = owner.last() {
        let tables = scope.tables.get(&owner.value.to_lowercase())?;
        let [table] = tables.iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        let name = format!("{}.{column}", known(table)?);
        return (!scope.has_others && schema.items.contains_key(&name)).then_some(name);
    }
    let tables: BTreeSet<_> = scope.tables.values().flatten().collect();
    let tables: Vec<_> = tables
        .into_iter()
        .map(|table| known(table))
        .collect::<Option<_>>()?;
    let is_clear = !scope.has_others && tables.iter().all(|table| schema.tables[*table]);
    let names = tables.iter().map(|table| format!("{table}.{column}"));
    let names: Vec<_> = names
        .filter(|name| schema.items.contains_key(name))
        .collect();
    match &names[..] {
        [only] if is_clear => Some(only.clone()),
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

fn wrong(schema: &Schema, scope: &Scope, place: impl Fn(Span) -> Place) -> Vec<(String, Finding)> {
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
        // A migration in code runs with the schema of its time.
        if is_migration(path) {
            continue;
        }
        // Most files have no SQL, and are not read again.
        let lower = text.to_lowercase();
        if !VERBS.iter().any(|verb| lower.contains(verb)) {
            continue;
        }
        let ignores = Ignores::new(path, text);
        for text in texts(language, File { path, text }) {
            let start = text.pieces.first().map_or(0, |piece| piece.start.line);
            let mut all = in_text(&known, &text, only_writes, &mut coverage);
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
    only_writes: bool,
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
    let is_other = is_for_another(schema.database, &start.path);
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
        if !only_writes {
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

/// Every text in the code, without the tests.
fn texts(language: Language, file: File<'_>) -> Vec<Text> {
    let mut found = Vec::new();
    match language {
        Language::Rust => {
            if let Ok(source) = syn::parse_file(file.text) {
                let items = without_tests(source.items);
                let tokens = items.iter().map(quote::ToTokens::to_token_stream);
                rust_texts(tokens.collect(), file.path, false, &mut found);
            }
        }
        _ => {
            let grammar = match language {
                Language::Java | Language::Kotlin => java::grammar(file.path),
                Language::Go => tree_sitter_go::LANGUAGE.into(),
                _ => file.typescript(),
            };
            if let Some(tree) = file.parse(&grammar) {
                tree_texts(file, tree.root_node(), &mut found);
            }
        }
    }
    found
}

fn without_tests(items: Vec<syn::Item>) -> Vec<syn::Item> {
    let is_test = |attributes: &[syn::Attribute]| {
        let mut texts = attributes
            .iter()
            .map(|one| one.meta.to_token_stream().to_string());
        texts.any(|text| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "test")
        })
    };
    let kept = items.into_iter().filter_map(|item| match item {
        syn::Item::Mod(one) if is_test(&one.attrs) => None,
        syn::Item::Fn(one) if is_test(&one.attrs) => None,
        syn::Item::Mod(mut one) => {
            one.content = one
                .content
                .map(|(brace, inner)| (brace, without_tests(inner)));
            Some(syn::Item::Mod(one))
        }
        other => Some(other),
    });
    kept.collect()
}

/// `query_as`, `fetchOne` and other names of functions that run SQL.
fn is_runner(name: &str) -> bool {
    let name = name.to_lowercase();
    let words = ["query", "exec", "select", "get", "prepare", "fetch"];
    words.iter().any(|word| name.contains(word)) && !name.contains("builder")
}

/// `is_run` says whether the tokens are what `query!(...)` gets.
fn rust_texts(tokens: TokenStream, path: &Arc<Path>, is_run: bool, found: &mut Vec<Text>) {
    // Something like `"SELECT ..." + $rest`, in a macro.
    let is_sum = |token: &TokenTree| matches!(token, TokenTree::Punct(one) if one.as_char() == '+');
    let is_run = is_run && !tokens.clone().into_iter().any(|token| is_sum(&token));
    let mut name = String::new();
    for token in tokens {
        match token {
            TokenTree::Ident(ident) => name = ident.to_string(),
            // The dot in `query(...).bind(...)`, or the comma after an argument.
            TokenTree::Punct(one) if matches!(one.as_char(), '.' | ',' | ';') => name.clear(),
            TokenTree::Group(group) => {
                let is_call = group.delimiter() == Delimiter::Parenthesis;
                let is_run = is_call && is_runner(&name);
                rust_texts(group.stream(), path, is_run, found);
                name.clear();
            }
            TokenTree::Literal(literal) => {
                let raw = literal.to_string();
                if let Ok(text) = syn::parse_str::<syn::LitStr>(&raw) {
                    let skipped = raw.find('"').map_or(1, |at| at + 1);
                    let start = literal.span().start();
                    let start = Place {
                        path: Arc::clone(path),
                        line: start.line,
                        column: start.column + 1 + skipped,
                        width: 1,
                    };
                    found.push(Text {
                        sql: text.value(),
                        pieces: vec![Piece {
                            at: Location::new(1, 1),
                            start,
                            is_exact: raw.starts_with('r') || !raw.contains('\\'),
                        }],
                        is_part: false,
                        is_run,
                    });
                }
            }
            TokenTree::Punct(_) => {}
        }
    }
}

/// JPA has a language of its own, with classes in place of tables.
fn is_jpql(file: File<'_>, node: Node<'_>) -> bool {
    let is_jpa = || file.text.contains(".persistence.") || file.text.contains(".data.jpa.");
    let text = || file.text(node);
    let is_query = match node.kind() {
        "annotation" => {
            let name = text()
                .trim_start_matches('@')
                .split('(')
                .next()
                .unwrap_or_default();
            ["Query", "NamedQuery", "NamedQueries"].contains(&name)
                && !text().contains("nativeQuery")
        }
        "method_invocation" | "call_expression" => {
            let before = text().split(['"']).next().unwrap_or_default();
            before.contains("createQuery(")
        }
        _ => false,
    };
    is_query && is_jpa()
}

/// Whether the text is only one part of `"SELECT ..." + rest`.
fn is_part(node: Node<'_>) -> bool {
    node.parent().is_some_and(|parent| {
        let kinds = [
            "binary_expression",
            "additive_expression",
            "parenthesized_expression",
        ];
        kinds.contains(&parent.kind())
    })
}

/// The name of the function that gets this, if it is an argument.
fn called<'a>(file: File<'a>, node: Node<'_>) -> Option<&'a str> {
    let mut list = node.parent()?;
    if list.kind() == "value_argument" {
        list = list.parent()?;
    }
    if !["argument_list", "arguments", "value_arguments"].contains(&list.kind()) {
        return None;
    }
    let before = file
        .text
        .get(list.parent()?.start_byte()..list.start_byte())?;
    // `queryForObject<User>` in TypeScript.
    let name = before.split('<').next().unwrap_or(before).trim_end();
    name.rsplit(['.', ' ']).next()
}

/// Whether the code runs the text as it is: `db.Query("...")`, `@SqlQuery("...")`, or a variable
/// that is only used in this way.
fn is_run(file: File<'_>, node: Node<'_>) -> bool {
    if let Some(name) = called(file, node) {
        return is_runner(name);
    }
    let mut above = node;
    while let Some(parent) = above.parent() {
        let (kind, name) = (parent.kind(), parent.child_by_field_name("name"));
        if kind == "annotation" {
            return name.is_some_and(|name| is_runner(file.text(name)));
        }
        let left = parent.child_by_field_name("left");
        let name = match kind {
            "expression_list" | "annotation_argument_list" | "element_value_pair" => None,
            "short_var_declaration" => left,
            "const_spec" | "var_spec" | "variable_declarator" => name,
            _ => return false,
        };
        if let Some(name) = name {
            return is_only_run(file, name);
        }
        above = parent;
    }
    false
}

/// Whether every use of the variable gives it to a function that runs it.
fn is_only_run(file: File<'_>, name: Node<'_>) -> bool {
    let mut block = name;
    while let Some(parent) = block.parent() {
        block = parent;
        if ["block", "statement_block"].contains(&block.kind()) {
            break;
        }
    }
    let (text, declared) = (file.text(name), name.byte_range());
    let mut uses = Vec::new();
    let mut open = vec![block];
    while let Some(node) = open.pop() {
        let is_name = node.kind().ends_with("identifier") && file.text(node) == text;
        if is_name && !declared.contains(&node.start_byte()) {
            uses.push(called(file, node).is_some_and(is_runner));
        }
        open.extend(children(node));
    }
    !uses.is_empty() && uses.iter().all(|is_run| *is_run)
}

/// The literals of `"SELECT id " + "FROM orders"`, if it has nothing else.
fn literals<'tree>(node: Node<'tree>) -> Option<Vec<Node<'tree>>> {
    const TEXTS: &[&str] = &[
        "interpreted_string_literal",
        "raw_string_literal",
        "string",
        "template_string",
        "string_literal",
        "multiline_string_literal",
    ];
    match node.kind() {
        kind if TEXTS.contains(&kind) => return Some(vec![node]),
        "parenthesized_expression" => {}
        "binary_expression" | "additive_expression" => {
            let is_sum = node.children(&mut node.walk()).any(|one| one.kind() == "+");
            if !is_sum {
                return None;
            }
        }
        _ => return None,
    }
    let all: Option<Vec<_>> = children(node).into_iter().map(literals).collect();
    all.map(|all| all.concat()).filter(|all| !all.is_empty())
}

/// What a literal says, with `{ }` in place of `${id}`, so that everything stays where it is.
fn said(file: File<'_>, node: Node<'_>) -> Option<(String, Place, bool)> {
    // shortcut: a text of Kotlin with `$id` is skipped. Read it when a project has many.
    if java::has_variable(file, node) {
        return None;
    }
    let raw = file.text(node);
    let quotes = if raw.starts_with("\"\"\"") { 3 } else { 1 };
    let mut inner = raw.get(quotes..raw.len().checked_sub(quotes)?)?.to_owned();
    let open = children(node).into_iter().rev();
    for one in open.filter(|one| one.kind() == "template_substitution") {
        let from = one.start_byte() - node.start_byte() - quotes;
        let to = one.end_byte() - node.start_byte() - quotes;
        let hidden = inner.get(from + 2..to.checked_sub(1)?)?;
        let blank = hidden.chars().map(|c| if c == '\n' { c } else { ' ' });
        let blank = format!("{{ {}}}", blank.collect::<String>());
        inner.replace_range(from..to, &blank);
    }
    let mut start = file.place(node);
    start.column += quotes;
    let is_raw = ["raw_string_literal", "multiline_string_literal"].contains(&node.kind());
    let is_exact = is_raw || !inner.contains('\\');
    let sql = if is_raw { inner } else { unescaped(&inner)? };
    Some((sql, start, is_exact))
}

fn joined(file: File<'_>, all: &[Node<'_>]) -> Option<(String, Vec<Piece>)> {
    let (mut sql, mut pieces) = (String::new(), Vec::new());
    for node in all {
        let (text, start, is_exact) = said(file, *node)?;
        let line = sql.matches('\n').count() + 1;
        let column = sql
            .rsplit('\n')
            .next()
            .map_or(0, |last| last.chars().count())
            + 1;
        let at = Location::new(line as u64, column as u64);
        pieces.push(Piece {
            at,
            start,
            is_exact,
        });
        sql.push_str(&text);
    }
    Some((sql, pieces))
}

fn tree_texts(file: File<'_>, node: Node<'_>, found: &mut Vec<Text>) {
    let mut open = vec![node];
    while let Some(node) = open.pop() {
        if is_jpql(file, node) {
            continue;
        }
        let Some(all) = literals(node) else {
            open.extend(children(node));
            continue;
        };
        found.extend(joined(file, &all).map(|(sql, pieces)| Text {
            sql,
            pieces,
            is_run: is_run(file, node),
            is_part: is_part(node),
        }));
    }
}
