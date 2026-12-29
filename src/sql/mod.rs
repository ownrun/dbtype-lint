//! Read the rules of SQL types and columns.

pub mod database;
pub(crate) mod dropped;
mod item;
pub mod migrations;
mod reader;
mod resolve;
mod schema;
pub(crate) mod unique;

use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::ObjectName;
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan, Tokenizer};

use crate::report::Place;
pub use item::{Item, ValueType, postgres_type};
pub use schema::Schema;

struct File<'a> {
    path: &'a Arc<Path>,
}

impl File<'_> {
    fn place(&self, span: Span) -> Place {
        place(self.path, span)
    }
}

/// The words of a rule that can be columns. The type in `'a'::text` and the function in
/// `length(name)` are not.
/// shortcut: only the first word of a type is left out. Leave out the others when a column has a
/// name such as `time`, from `timestamp with time zone`. Until then, its table loses such rules.
pub fn values_in(rule: &str) -> Vec<String> {
    // MySQL and SQLite can have `name` for "name".
    let mut tokens = Tokenizer::new(&PostgreSqlDialect {}, &rule.replace('`', "\""))
        .tokenize()
        .unwrap_or_default();
    tokens.retain(|token| !matches!(token, Token::Whitespace(_)));
    let starts_type = |token: &Token| match token {
        Token::DoubleColon => true,
        Token::Word(word) => word.keyword == Keyword::AS,
        _ => false,
    };
    let is_type = |mut at: usize| {
        // `app.word` starts at `app`.
        while at >= 2 && tokens[at - 1] == Token::Period {
            at -= 2;
        }
        at >= 1 && starts_type(&tokens[at - 1])
    };
    let is_function = |at: usize| tokens.get(at + 1) == Some(&Token::LParen);
    let words = tokens.iter().enumerate();
    words
        .filter(|(at, _)| !is_type(*at) && !is_function(*at))
        .filter_map(|(_, token)| match token {
            Token::Word(word) => Some(word.value.clone()),
            _ => None,
        })
        .collect()
}

/// The last names of the tables in `CREATE TRIGGER ... ON orders`.
pub fn triggered(tokens: &[TokenWithSpan]) -> Vec<String> {
    let words = tokens.iter().filter_map(|token| match &token.token {
        Token::Word(word) => Some(word.value.to_lowercase()),
        Token::Period => Some(".".to_owned()),
        _ => None,
    });
    let words: Vec<_> = words.collect();
    let starts = (0..words.len()).filter(|at| words[*at] == "trigger");
    let tables = starts.filter_map(|at| {
        let mut rest = words[at..].iter().skip_while(|word| *word != "on").skip(1);
        let mut last = rest.next()?;
        while rest.next().is_some_and(|word| word == ".") {
            last = rest.next()?;
        }
        Some(last.clone())
    });
    tables.collect()
}

pub fn place(path: &Arc<Path>, span: Span) -> Place {
    let (start, end) = (span.start, span.end);
    let width = if end.line == start.line {
        end.column.saturating_sub(start.column)
    } else {
        u64::from(u16::MAX)
    };
    Place {
        path: Arc::clone(path),
        line: usize::try_from(start.line).unwrap_or(1).max(1),
        column: usize::try_from(start.column).unwrap_or(1).max(1),
        width: usize::try_from(width).unwrap_or(1),
    }
}

/// Words between CREATE and TABLE.
pub const MODIFIERS: &[Keyword] = &[
    Keyword::UNLOGGED,
    Keyword::TEMP,
    Keyword::TEMPORARY,
    Keyword::GLOBAL,
    Keyword::LOCAL,
    Keyword::FOREIGN,
];

/// Names without quotes and in lower case, as PostgreSQL reads them.
pub fn key(name: &ObjectName) -> String {
    name.to_string()
        .replace(['"', '`', '[', ']'], "")
        .to_lowercase()
}
