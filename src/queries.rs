//! Values that SQL compares with a column, or writes to it, and that the column can never hold: in
//! the queries of the code, in partial indexes and in rules over several columns.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens as _;
use sqlparser::ast::{
    Assignment, AssignmentTarget, BinaryOperator, Expr, InTarget, ObjectName, OnConflictAction,
    OnInsert, Query, SetExpr, Statement, TableFactor, TableObject, Value, Visit as _, Visitor,
};
use sqlparser::tokenizer::{Location, Span, Token};
use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, children, unescaped};
use crate::java;
use crate::report::{Finding, Kind, Place};
use crate::sql::{Schema, key, place};

/// A text with SQL, and where its first character is.
struct Text {
    sql: String,
    start: Place,
    /// Lines and columns are the same in the file. Escapes can move them.
    is_exact: bool,
}

/// The tables that a statement names.
#[derive(Default)]
struct Scope {
    /// By alias, or by the last part of the name.
    tables: BTreeMap<String, BTreeSet<String>>,
    /// Other sources of columns: queries, functions and tables that are not in the files.
    has_others: bool,
    used: Vec<(Expr, Expr)>,
    /// How many of `used` write the value. They come first.
    written: usize,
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
                self.used.push((column, one.value.clone()));
            }
        }
    }
}

impl Visitor for Scope {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.has_others |= query.with.is_some();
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
            _ => self.has_others = true,
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq | BinaryOperator::NotEq,
                right,
            } => {
                self.used.push(((**left).clone(), (**right).clone()));
                self.used.push(((**right).clone(), (**left).clone()));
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

/// The column in the schema. Nothing if it could be another one.
fn column_of(schema: &Schema, scope: &Scope, expr: &Expr) -> Option<String> {
    let known = |table: &str| {
        let mut all = schema.tables.keys().filter(|name| {
            *name == table
                || name.rsplit('.').next() == Some(table)
                || table.strip_prefix("public.") == Some(name)
        });
        let first = all.next()?;
        all.next().is_none().then_some(first)
    };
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
) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    for (path, text) in files {
        // A migration in code runs with the schema of its time.
        let mut folders = path
            .iter()
            .map(|part| part.to_string_lossy().to_lowercase());
        if folders.any(|one| one.starts_with("migration")) {
            continue;
        }
        // Most files have no SQL, and are not read again.
        let lower = text.to_lowercase();
        if !VERBS.iter().any(|verb| lower.contains(verb)) {
            continue;
        }
        for text in texts(language, File { path, text }) {
            found.extend(in_text(schema, &text, only_writes));
        }
    }
    found
}

const VERBS: &[&str] = &["select", "insert", "update", "delete", "with", "replace"];

fn in_text(schema: &Schema, text: &Text, only_writes: bool) -> Vec<(String, Finding)> {
    let first = text.sql.split_whitespace().next().unwrap_or_default();
    if !VERBS.contains(&first.to_lowercase().as_str()) {
        return Vec::new();
    }
    let Ok(tokens) = schema.database.tokens(&text.sql) else {
        return Vec::new();
    };
    let at = |span: Span| {
        let start = &text.start;
        if !text.is_exact {
            return start.clone();
        }
        let first = |at: Location| match at.line {
            1 => Location::new(start.line as u64, at.column + start.column as u64 - 1),
            line => Location::new(start.line as u64 + line - 1, at.column),
        };
        place(&start.path, Span::new(first(span.start), first(span.end)))
    };
    let statements = tokens.split(|token| token.token == Token::SemiColon);
    let statements = statements.filter_map(|tokens| schema.database.parse(tokens).ok());
    statements
        .flat_map(|statement| {
            let mut scope = scope(&statement);
            if only_writes {
                scope.used.truncate(scope.written);
            }
            wrong(schema, &scope, at)
        })
        .collect()
}

/// Every text in the code, without the tests.
fn texts(language: Language, file: File<'_>) -> Vec<Text> {
    let mut found = Vec::new();
    match language {
        Language::Rust => {
            if let Ok(source) = syn::parse_file(file.text) {
                let items = without_tests(source.items);
                let tokens = items.iter().map(quote::ToTokens::to_token_stream);
                rust_texts(tokens.collect(), file.path, &mut found);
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

fn rust_texts(tokens: TokenStream, path: &Arc<Path>, found: &mut Vec<Text>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => rust_texts(group.stream(), path, found),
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
                        start,
                        is_exact: raw.starts_with('r') || !raw.contains('\\'),
                    });
                }
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) => {}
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

fn tree_texts(file: File<'_>, node: Node<'_>, found: &mut Vec<Text>) {
    let mut open = vec![node];
    while let Some(node) = open.pop() {
        let is_text = [
            "interpreted_string_literal",
            "raw_string_literal",
            "string",
            "template_string",
            "string_literal",
            "multiline_string_literal",
        ];
        if is_jpql(file, node) {
            continue;
        }
        if !is_text.contains(&node.kind()) {
            open.extend(children(node));
            continue;
        }
        let raw = file.text(node);
        let quotes = if raw.starts_with("\"\"\"") { 3 } else { 1 };
        let end = raw.len().saturating_sub(quotes);
        let inner = raw.get(quotes..end).unwrap_or_default();
        let is_raw = ["raw_string_literal", "multiline_string_literal"].contains(&node.kind());
        // `${status}` is a value that only the running code knows.
        let has_parts = java::has_variable(file, node)
            || children(node)
                .iter()
                .any(|one| one.kind() == "template_substitution");
        let sql = match is_raw {
            _ if has_parts => None,
            true => Some(inner.to_owned()),
            false => unescaped(inner),
        };
        let mut start = file.place(node);
        start.column += quotes;
        found.extend(sql.map(|sql| Text {
            sql,
            start,
            is_exact: is_raw || !inner.contains('\\'),
        }));
    }
}
