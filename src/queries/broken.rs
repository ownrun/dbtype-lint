//! SQL that no database can read, such as `JOIN ON orders`.
//!
//! The parser does not know everything that databases do, so its error alone says nothing. Two words
//! that never stand next to each other do, if the SQL can be read without one of them.

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, TokenWithSpan, Whitespace};

use crate::sql::database::{Database, keyword};

/// `first` and `second` are next to each other, and `before` comes before them. All these words are
/// reserved in every database. `SET` and `BY` are not, so a column can have such a name.
fn is_impossible(
    before: Option<&TokenWithSpan>,
    first: &TokenWithSpan,
    second: &TokenWithSpan,
) -> bool {
    use Keyword::{AND, AS, BY, FROM, GROUP, HAVING, JOIN, ON, OR, ORDER, WHERE};
    // `:from`, `@order`, `dates.from` and `AS from` are names.
    let is_name = before.is_some_and(|one| {
        let signs = [Token::Colon, Token::AtSign, Token::Period];
        signs.contains(&one.token) || keyword(one) == Some(AS)
    });
    let before = before.and_then(keyword);
    let next = keyword(second);
    let is_comma = |one: &TokenWithSpan| one.token == Token::Comma;
    // The clauses that can only follow something complete.
    let ends = matches!(next, Some(FROM | WHERE | GROUP | HAVING | ORDER));
    let ends = ends || matches!(next, Some(AND | OR)) || is_comma(second);
    let closes = second.token == Token::RParen;
    match keyword(first) {
        _ if is_comma(first) => (ends || closes) && !matches!(next, Some(AND | OR)),
        _ if is_name => false,
        Some(JOIN) => ends || closes || matches!(next, Some(ON | JOIN)),
        Some(FROM | WHERE | HAVING | ON | AND | OR) => ends || closes,
        Some(BY) => (ends || closes) && matches!(before, Some(GROUP | ORDER)),
        _ => false,
    }
}

/// The two words, if one of them has to go.
pub fn broken(
    database: Database,
    tokens: &[TokenWithSpan],
) -> Option<(TokenWithSpan, TokenWithSpan)> {
    let is_space = |one: &TokenWithSpan| {
        matches!(
            one.token,
            Token::Whitespace(Whitespace::Space | Whitespace::Newline | Whitespace::Tab)
        )
    };
    // A comment stays: some libraries put a condition in its place.
    let tokens: Vec<_> = tokens
        .iter()
        .filter(|one| !is_space(one))
        .cloned()
        .collect();
    let at = (1..tokens.len()).find(|at| {
        let before = at.checked_sub(2).map(|before| &tokens[before]);
        is_impossible(before, &tokens[at - 1], &tokens[*at])
    })?;
    let can_read = |gone: usize| {
        let mut rest = tokens.clone();
        rest.remove(gone);
        database.reads_all(&rest)
    };
    (can_read(at - 1) || can_read(at)).then(|| (tokens[at - 1].clone(), tokens[at].clone()))
}
