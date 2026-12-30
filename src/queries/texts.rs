//! The texts with SQL in the code, and where they are in the files.

use std::path::Path;
use std::sync::Arc;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens as _;
use sqlparser::tokenizer::{Location, Span};
use tree_sitter::Node;

use crate::code::{File, Language, children, unescaped};
use crate::java;
use crate::python;
use crate::queries::VERBS;
use crate::report::Place;
use crate::sql::place;

/// One literal of the code.
pub(super) struct Piece {
    /// Its first character in the whole text.
    at: Location,
    pub(super) start: Place,
    /// Lines and columns are the same in the file. Escapes can move them.
    is_exact: bool,
}

/// A text with SQL.
pub(super) struct Text {
    pub(super) sql: String,
    /// More than one for `"SELECT id " + "FROM orders"`.
    pub(super) pieces: Vec<Piece>,
    /// The code adds more to it.
    pub(super) is_part: bool,
    /// The code gives it to `query(...)` or the like as it is.
    pub(super) is_run: bool,
    /// Django puts it into a query, whose tables it can name: `RawSQL("...")`, `extra(select=...)`.
    pub(super) is_inner: bool,
}

impl Text {
    pub(super) fn place(&self, span: Span) -> Option<Place> {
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

/// Whether a text that nobody can read is SQL at all, and not something like `Select a color`.
pub(super) fn is_sql(text: &str) -> bool {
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

/// Every text in the code, without the tests.
pub(super) fn texts(language: Language, file: File<'_>) -> Vec<Text> {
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
                Language::Python => tree_sitter_python::LANGUAGE.into(),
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
                        is_inner: false,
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
            // Python
            "binary_operator",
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
    // `execute(text("..."))` of SQLAlchemy.
    if list.parent()?.kind() == "call" && before.rsplit('.').next() == Some("text") {
        return called(file, list.parent()?);
    }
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
            "assignment" if is_python(file) => left,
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
        "parenthesized_expression" | "concatenated_string" => {}
        "binary_expression" | "additive_expression" | "binary_operator" => {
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
    if is_python(file) {
        return said_in_python(file, node);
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

fn is_python(file: File<'_>) -> bool {
    file.path.extension().is_some_and(|ending| ending == "py")
}

/// `f"... {name}"` has `{    }` in place of the name.
fn said_in_python(file: File<'_>, node: Node<'_>) -> Option<(String, Place, bool)> {
    let (prefix, inner, quotes) = python::tree::literal(file, node)?;
    let mut inner = inner.to_owned();
    for one in children(node).into_iter().rev() {
        if one.kind() == "interpolation" {
            let from = one.start_byte() - node.start_byte() - quotes;
            let to = one.end_byte() - node.start_byte() - quotes;
            let hidden = inner.get(from + 1..to.checked_sub(1)?)?;
            let blank = hidden.chars().map(|c| if c == '\n' { c } else { ' ' });
            let blank = format!("{{{}}}", blank.collect::<String>());
            inner.replace_range(from..to, &blank);
        }
    }
    let mut start = file.place(node);
    start.column += quotes;
    let is_raw = prefix.contains('r');
    // `"""\` hides the end of the first line. With it, the other lines are where they are in the file.
    if !is_raw && inner.starts_with("\\\n") {
        inner.remove(0);
    }
    let is_exact = is_raw || !inner.contains('\\');
    let sql = match is_raw {
        true => inner,
        false => python::tree::unescaped(&inner)?,
    };
    let is_text = !prefix.contains('b') && python::tree::is_known(&sql);
    is_text.then_some((sql, start, is_exact))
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
        // The text that says what a function does.
        let is_alone = node
            .parent()
            .is_some_and(|one| one.kind() == "expression_statement");
        if is_alone && is_python(file) && node.kind() == "string" {
            continue;
        }
        let Some(all) = literals(node) else {
            open.extend(children(node));
            continue;
        };
        found.extend(joined(file, &all).map(|(sql, pieces)| {
            let first = sql.split_whitespace().next().unwrap_or_default();
            // Asked for each text, and slow in a file with thousands of constants.
            let is_sql = VERBS.contains(&first.to_lowercase().as_str());
            Text {
                sql,
                pieces,
                is_run: is_sql && is_run(file, node),
                is_part: is_part(node),
                is_inner: is_sql && is_python(file) && is_inner(file, node),
            }
        }));
    }
}

fn is_inner(file: File<'_>, node: Node<'_>) -> bool {
    let mut above = node.parent();
    while let Some(one) = above.filter(|one| !one.kind().ends_with("_statement")) {
        let name = one
            .child_by_field_name("function")
            .filter(|_| one.kind() == "call");
        let name = name.map(|name| file.text(name).rsplit('.').next().unwrap_or_default());
        if name.is_some_and(|name| ["RawSQL", "extra"].contains(&name.trim())) {
            return true;
        }
        above = one.parent();
    }
    false
}
