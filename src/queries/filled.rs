//! Places in SQL that the running code fills in: `?`, `{}`, `%s` and `${id}`.
//!
//! One that stands where only a value can stand is read as a parameter. Any other can be a table or
//! a condition, so nobody can say what the whole text means.

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan};

use crate::sql::database::{Database, keyword};

pub struct Filled {
    pub tokens: Vec<TokenWithSpan>,
    /// Some places are parameters now.
    pub has_values: bool,
    /// Some places are still open.
    pub has_rest: bool,
    /// `?`, where PostgreSQL itself has `$1`.
    pub has_questions: bool,
    /// `$1`
    pub has_dollars: bool,
    /// `%s` or `%(name)s`
    pub has_percents: bool,
}

fn is_space(one: &TokenWithSpan) -> bool {
    matches!(one.token, Token::Whitespace(_))
}

/// How many tokens `{}`, `{name:?}`, `%s` or `%(name)s` has.
fn mark(tokens: &[TokenWithSpan]) -> Option<usize> {
    match (&tokens.first()?.token, tokens.get(1).map(|one| &one.token)) {
        (Token::LBrace, _) => {
            let is_inner = |one: &TokenWithSpan| {
                is_space(one)
                    || matches!(
                        one.token,
                        Token::Word(_) | Token::Number(..) | Token::Colon | Token::Question
                    )
            };
            let inner = tokens[1..].iter().take_while(|one| is_inner(one)).count();
            (tokens.get(inner + 1)?.token == Token::RBrace).then_some(inner + 2)
        }
        (Token::Mod, Some(Token::Word(word))) => {
            let is_verb = ["s", "d", "v", "q"].contains(&word.value.as_str());
            is_verb.then_some(2)
        }
        // `%(name)s` in Python.
        (Token::Mod, Some(Token::LParen)) => match tokens
            .get(2..5)?
            .iter()
            .map(|one| &one.token)
            .collect::<Vec<_>>()[..]
        {
            [Token::Word(_), Token::RParen, Token::Word(end)] if end.value == "s" => Some(5),
            _ => None,
        },
        _ => None,
    }
}

/// `{}`, `{name}` or `%s` inside of a text or a name. `%%` can stand for one `%`.
fn has_mark(text: &str) -> bool {
    let is_name = |name: &str| {
        name.chars()
            .all(|c| c.is_alphanumeric() || "_:?. ![]".contains(c))
    };
    let mut braces = text.split('{').skip(1);
    braces.any(|rest| rest.split_once('}').is_some_and(|(name, _)| is_name(name)))
        || ["%s", "%d", "%v", "%q", "%(", "%%"]
            .iter()
            .any(|one| text.contains(one))
}

/// Whether the next token is inside of `IN (...)` or `VALUES (...), (...)`.
fn is_in_list(before: &[TokenWithSpan]) -> bool {
    let mut depth = 0_usize;
    for (at, one) in before.iter().enumerate().rev() {
        match one.token {
            Token::RParen => depth += 1,
            Token::LParen if depth > 0 => depth -= 1,
            Token::LParen => {
                let inner = before.get(at + 1).and_then(keyword);
                let ahead = &before[..at];
                return match ahead {
                    _ if matches!(inner, Some(Keyword::SELECT | Keyword::WITH)) => false,
                    [.., end, comma] if comma.token == Token::Comma => {
                        end.token == Token::RParen && is_in_list(&ahead[..ahead.len() - 2])
                    }
                    [.., word] => {
                        matches!(keyword(word), Some(Keyword::IN | Keyword::VALUES))
                    }
                    [] => false,
                };
            }
            _ => {}
        }
    }
    false
}

/// Whether only a value can come after these.
fn needs_value(before: &[TokenWithSpan]) -> bool {
    use Keyword::{AND, BETWEEN, ILIKE, LIKE, LIMIT, OFFSET};
    let Some(last) = before.last() else {
        return false;
    };
    match last.token {
        Token::Eq | Token::Neq | Token::Lt | Token::Gt | Token::LtEq | Token::GtEq => true,
        Token::LParen | Token::Comma => is_in_list(before),
        _ => match keyword(last) {
            Some(LIMIT | OFFSET | LIKE | ILIKE | BETWEEN) => true,
            Some(AND) => {
                matches!(before, [.., between, _, _] if keyword(between) == Some(BETWEEN))
            }
            _ => false,
        },
    }
}

/// `?` after a column is an operator of PostgreSQL, as in `tags ? 'new'`.
fn is_operator(before: &[TokenWithSpan]) -> bool {
    before.last().is_none_or(|last| match &last.token {
        Token::Word(word) => {
            use Keyword::{
                AND, BETWEEN, BY, DISTINCT, ELSE, ILIKE, INTERVAL, LIKE, LIMIT, NOT, OFFSET, OR,
                RETURNING, SELECT, THEN, WHEN, WHERE,
            };
            let words = [
                AND, BETWEEN, BY, DISTINCT, ELSE, ILIKE, INTERVAL, LIKE, LIMIT, NOT, OFFSET, OR,
                RETURNING, SELECT, THEN, WHEN, WHERE,
            ];
            word.quote_style.is_some() || !words.contains(&word.keyword)
        }
        Token::RParen
        | Token::RBracket
        | Token::Number(..)
        | Token::SingleQuotedString(_)
        | Token::Placeholder(_) => true,
        _ => false,
    })
}

/// `<>?` and the start of `>%s` are one operator for the tokenizer of PostgreSQL.
fn split(one: &TokenWithSpan, next: Option<&TokenWithSpan>) -> Option<[TokenWithSpan; 2]> {
    let Token::CustomBinaryOperator(text) = &one.token else {
        return None;
    };
    let is_percent = next.is_some_and(|next| match &next.token {
        Token::Word(word) => word.value == "s",
        Token::LParen => true,
        _ => false,
    });
    let (text, last) = match text.strip_suffix('%').filter(|_| is_percent) {
        Some(text) => (text, Token::Mod),
        None => (text.strip_suffix('?')?, Token::Question),
    };
    let token = match text {
        "=" => Token::Eq,
        "<>" | "!=" => Token::Neq,
        "<" => Token::Lt,
        ">" => Token::Gt,
        "<=" => Token::LtEq,
        ">=" => Token::GtEq,
        _ if last == Token::Mod => Token::CustomBinaryOperator(text.to_owned()),
        _ => return None,
    };
    let sign = TokenWithSpan::new(token, one.span);
    Some([sign, TokenWithSpan::new(last, one.span)])
}

pub fn filled(database: Database, tokens: &[TokenWithSpan]) -> Filled {
    let tokens: Vec<_> = tokens
        .iter()
        .enumerate()
        .flat_map(|(at, one)| {
            split(one, tokens.get(at + 1)).map_or_else(|| vec![one.clone()], Vec::from)
        })
        .collect();
    let mut found = Filled {
        tokens: Vec::new(),
        has_values: false,
        has_rest: false,
        has_questions: false,
        has_dollars: false,
        has_percents: false,
    };
    // Without spaces.
    let mut before: Vec<TokenWithSpan> = Vec::new();
    let value = |span: Span| TokenWithSpan::new(Token::Placeholder("?".to_owned()), span);
    let mut at = 0;
    while let Some(one) = tokens.get(at) {
        let mut length = 1;
        let mut next = one.clone();
        match &one.token {
            Token::Question if database.is_postgres() && !is_operator(&before) => {
                next = value(one.span);
                found.has_questions = true;
            }
            Token::Placeholder(name) if name.starts_with('$') => found.has_dollars = true,
            Token::SingleQuotedString(text) if has_mark(text) => {
                next = value(one.span);
                found.has_values = true;
            }
            Token::Word(word) if word.quote_style.is_some() && has_mark(&word.value) => {
                found.has_rest = true;
            }
            _ => {
                if let Some(count) = mark(&tokens[at..]) {
                    // `{table}.id`, `{prefix}_id` and `{name}(id)`
                    let goes_on = tokens.get(at + count).is_some_and(|after| {
                        matches!(
                            after.token,
                            Token::Period
                                | Token::Word(_)
                                | Token::Number(..)
                                | Token::LBrace
                                | Token::LParen
                                | Token::Mod
                        )
                    });
                    if needs_value(&before) && !goes_on {
                        found.has_percents |= one.token == Token::Mod;
                        next = value(one.span.union(&tokens[at + count - 1].span));
                        length = count;
                        found.has_values = true;
                    } else {
                        found.has_rest = true;
                    }
                }
            }
        }
        if !is_space(&next) {
            before.push(next.clone());
        }
        found.tokens.push(next);
        at += length;
    }
    found
}
