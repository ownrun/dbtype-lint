//! Statements inside of others: in procedures, in prepared texts and in the body of `DO`.

use std::path::Path;
use std::sync::Arc;

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Location, Span, Token, TokenWithSpan};

use crate::report::Place;
use crate::sql::database::{is_same_name, is_word, keyword};
use crate::sql::migrations::table::Failure;
use crate::sql::migrations::words::{
    dynamic_change, is_about_keys, name_of, names_if_missing, start,
};
use crate::sql::migrations::{Migrations, find, last};
use crate::sql::place;

impl Migrations {
    /// MySQL has no conditions outside of procedures, so many migrations make one, call it and drop
    /// it. The statements in its body do not run on their own.
    pub(super) fn without_procedures(
        &mut self,
        path: &Arc<Path>,
        tokens: Vec<TokenWithSpan>,
    ) -> Vec<TokenWithSpan> {
        let mut kept = Vec::new();
        let mut rest = &tokens[..];
        let kinds = [
            Keyword::PROCEDURE,
            Keyword::FUNCTION,
            Keyword::TRIGGER,
            Keyword::EVENT,
        ];
        while let Some(at) = rest
            .iter()
            .position(|t| keyword(t) == Some(Keyword::CREATE))
        {
            let statement = &rest[at..];
            let end = statement.iter().position(|t| t.token == Token::SemiColon);
            let head = &statement[..end.unwrap_or(statement.len())];
            let words = || head.iter().filter_map(keyword);
            let is_routine = words().take(8).any(|word| kinds.contains(&word));
            let begin = head.iter().position(|t| keyword(t) == Some(Keyword::BEGIN));
            let Some(begin) = begin.filter(|_| is_routine) else {
                let end = at + head.len();
                kept.extend_from_slice(&rest[..end]);
                rest = &rest[end..];
                continue;
            };
            kept.extend_from_slice(&rest[..at]);
            let solid: Vec<_> = statement
                .iter()
                .enumerate()
                .skip(begin)
                .filter(|(_, token)| !matches!(token.token, Token::Whitespace(_)))
                .collect();
            let mut depth = 0;
            let end = solid.iter().enumerate().find_map(|(index, (at, token))| {
                let word = |index: usize| solid.get(index).and_then(|(_, token)| keyword(token));
                let ends_block = solid.get(index + 1).is_some_and(|(_, token)| {
                    ["IF", "LOOP", "WHILE", "REPEAT"]
                        .iter()
                        .any(|word| is_word(token, word))
                });
                match keyword(token) {
                    Some(Keyword::BEGIN) => depth += 1,
                    Some(Keyword::CASE)
                        if index.checked_sub(1).and_then(word) != Some(Keyword::END) =>
                    {
                        depth += 1;
                    }
                    Some(Keyword::END) if !ends_block => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(*at)
            });
            let end = end.map_or(statement.len(), |end| end + 1);
            let body: String = statement[..end]
                .iter()
                .map(|t| t.token.to_string())
                .collect();
            let here = place(path, statement[0].span);
            if dynamic_change(&body).is_some() {
                self.doubt_words(&body, "a procedure can do it", &here);
                let what = "a procedure that can change tables".to_owned();
                self.left_out.push((what, here));
            }
            rest = &statement[end..];
        }
        kept.extend_from_slice(rest);
        kept
    }

    /// A script that makes `ALTER TABLE %I ALTER COLUMN %I SET NOT NULL` can mean every column.
    fn forget_null(&mut self, texts: &str) {
        let words: Vec<_> = texts.split_whitespace().map(str::to_uppercase).collect();
        let changes =
            |words: &[String]| ["SET", "DROP"].contains(&words[0].as_str()) && words[1] == "NOT";
        if words.windows(2).any(changes) {
            let columns = self
                .tables
                .values_mut()
                .flat_map(|table| &mut table.columns);
            columns.for_each(|column| column.takes_null = None);
        }
    }

    /// A text with a statement that a later `PREPARE` and `EXECUTE` run.
    pub(super) fn read_prepared(
        &mut self,
        path: &Arc<Path>,
        tokens: &[TokenWithSpan],
        here: &Place,
    ) {
        let texts: Vec<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::SingleQuotedString(text) | Token::DoubleQuotedString(text) => {
                    Some((text.as_str(), token.span))
                }
                _ => None,
            })
            .collect();
        let is_change = |(text, _): &&(&str, Span)| dynamic_change(text).is_some();
        let changes: Vec<_> = texts.iter().filter(is_change).collect();
        // A foreign key has no rule for values.
        let is_key = |(text, _): &&(&str, Span)| {
            text.to_uppercase().contains(" DROP FOREIGN KEY ") && !text.contains(',')
        };
        let (text, span) = match changes[..] {
            _ if changes.iter().all(is_key) => return,
            [(text, span)] if !tokens.iter().any(|token| is_word(token, "CONCAT")) => (text, span),
            _ => {
                let all: Vec<_> = texts.iter().map(|(text, _)| *text).collect();
                self.doubt_words(&all.join(" "), "a text has the statement", here);
                let what = "a text with a statement about tables".to_owned();
                return self.left_out.push((what, here.clone()));
            }
        };
        let Ok(mut inner) = self.database.tokens(text) else {
            self.doubt_words(text, "a text has the statement", here);
            let what = "a text that cannot be read".to_owned();
            return self.left_out.push((what, here.clone()));
        };
        inner.iter_mut().for_each(|token| token.span = *span);
        let is_open = tokens
            .iter()
            .any(|token| is_word(token, "IF") || is_word(token, "CASE"));
        // `IF((SELECT ... FROM information_schema.columns WHERE column_name = 'note') > 0, ...)` is
        // there so that the change is made only once.
        let is_about = |name: &str| {
            let mut others = texts.iter().filter(|(other, _)| other != text);
            others.any(|(other, _)| other.eq_ignore_ascii_case(name))
        };
        let is_catalog = tokens
            .iter()
            .any(|token| is_word(token, "information_schema"));
        for piece in inner.split(|token| token.token == Token::SemiColon) {
            let Some(at) = start(piece) else {
                continue;
            };
            let piece = &piece[at..];
            let table = name_of(piece);
            let is_named = |token: &TokenWithSpan| match &token.token {
                Token::Word(word) => {
                    !word.value.eq_ignore_ascii_case(last(&table)) && is_about(&word.value)
                }
                _ => false,
            };
            let is_once = is_catalog && is_about(last(&table)) && piece.iter().any(is_named);
            let drops = piece
                .iter()
                .any(|token| keyword(token) == Some(Keyword::DROP));
            let mut trial = self.clone();
            match trial.change(path, piece, !is_open) {
                Err((_, Failure::Exists)) if is_open => continue,
                Err(_) if is_once && drops && find(&self.tables, &table).is_some() => continue,
                Err((name, why)) => trial.give_up(&name, why, here),
                Ok(()) if is_open && !is_once && trial.differs_from(self, here) => {
                    let what = "a text that changes tables only in some cases".to_owned();
                    trial.left_out.push((what, here.clone()));
                }
                Ok(()) => {}
            }
            *self = trial;
        }
    }

    /// The body of `DO`. Without a condition it is a list of statements.
    pub(super) fn read_script(
        &mut self,
        path: &Arc<Path>,
        body: &str,
        at: Location,
        skipped: usize,
        here: &Place,
    ) {
        let Ok(mut tokens) = self.database.tokens(body) else {
            let why = "this script cannot be read";
            if self.doubt_words(body, why, here) {
                self.left_out.push((why.to_owned(), here.clone()));
            }
            return;
        };
        move_to(&mut tokens, at, skipped);
        let texts: Vec<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::SingleQuotedString(text) => Some(text.as_str()),
                Token::DollarQuotedString(text) => Some(text.value.as_str()),
                _ => None,
            })
            .collect();
        let has = |word: Keyword| tokens.iter().any(|token| keyword(token) == Some(word));
        if has(Keyword::EXECUTE) {
            self.doubt_executed(body, &texts, here);
        }

        let pieces: Vec<_> = tokens
            .split(|token| token.token == Token::SemiColon)
            .collect();
        // `IF` and others start a statement. In `ADD COLUMN IF NOT EXISTS` it does not.
        let first = |piece: &&[TokenWithSpan]| {
            let mut words = piece.iter().filter_map(keyword);
            words.find(|word| *word != Keyword::BEGIN)
        };
        let is_control = |piece: &&&[TokenWithSpan]| {
            let words = ["IF", "LOOP", "WHILE", "FOR", "FOREACH", "CASE"];
            let mut tokens = piece.iter().filter_map(|token| match &token.token {
                Token::Word(word) => Some(word.value.to_uppercase()),
                _ => None,
            });
            tokens
                .find(|word| word != "BEGIN")
                .is_some_and(|word| words.contains(&word.as_str()))
        };
        let controls: Vec<_> = pieces.iter().filter(is_control).collect();
        let is_open = !controls.is_empty() || has(Keyword::RETURN);

        let has_elsif = tokens.iter().any(|token| match &token.token {
            Token::Word(word) => ["ELSIF", "ELSEIF"].contains(&word.value.to_uppercase().as_str()),
            _ => false,
        });
        let missing = match controls[..] {
            [only] if !has(Keyword::RETURN) && !has(Keyword::ELSE) && !has_elsif => {
                names_if_missing(only)
            }
            _ => Vec::new(),
        };
        let is_named = |name: &str| {
            let mut names = missing.iter();
            names.any(|one| is_same_name(one, name, str::to_lowercase))
        };
        let is_there = |piece: &&[TokenWithSpan]| {
            start(piece).is_none_or(|at| {
                let name = name_of(&piece[at..]);
                keyword(&piece[at]) == Some(Keyword::CREATE)
                    && is_named(last(&name))
                    && (self.types.contains_key(&name) || self.tables.contains_key(&name))
            })
        };
        // It only makes what is there already.
        if pieces.iter().all(is_there) {
            return;
        }

        let mut trial = self.clone();
        for piece in &pieces {
            let Some(at) = start(piece) else {
                continue;
            };
            let is_handler = first(piece) == Some(Keyword::EXCEPTION);
            // Such as a type that is there already. PostgreSQL takes back the whole script then.
            match trial.change(path, &piece[at..], is_open || !has(Keyword::EXCEPTION)) {
                Err((_, Failure::Exists)) => return,
                Err((name, why)) => trial.give_up(&name, why, here),
                Ok(()) if is_handler => {
                    let why = "a script does it after an error".into();
                    trial.give_up(&name_of(&piece[at..]), why, here);
                }
                Ok(()) => {}
            }
        }
        let (before, after) = (self.names(), trial.names());
        let is_first_time = after.difference(&before).any(|(_, name)| is_named(name));
        if is_open && !is_first_time && trial.differs_from(self, here) {
            let what = "a script that changes tables or types only in some cases";
            trial.left_out.push((what.to_owned(), here.clone()));
        }
        *self = trial;
    }

    /// Doubt what a script can change with the statements that it makes and runs with `EXECUTE`.
    fn doubt_executed(&mut self, body: &str, texts: &[&str], here: &Place) {
        self.forget_null(&texts.join(" "));
        if !is_about_keys(texts) {
            let why = "a script makes the statement";
            let found = match dynamic_change(&texts.join(" ")) {
                Some(Keyword::ALTER) => {
                    let is_named = self.doubt_words(body, why, here);
                    let mut words = texts.iter().flat_map(|text| text.split_whitespace());
                    // A loop over the tables in the catalog names none of them.
                    if !is_named && words.any(|word| word.eq_ignore_ascii_case("add")) {
                        let tables = self.tables.values_mut();
                        tables.for_each(|table| table.is_unsure = true);
                    }
                    true
                }
                found => found.is_some(),
            };
            if found {
                let what = "a script that makes statements about tables or types";
                self.left_out.push((what.to_owned(), here.clone()));
            }
        }
    }
}

/// Give the tokens of a script their places in the file. The script starts at `at`, after `skipped`
/// characters such as `$$`.
fn move_to(tokens: &mut [TokenWithSpan], at: Location, skipped: usize) {
    let shift = |found: Location| {
        let column = if found.line == 1 {
            found.column + at.column + skipped as u64 - 1
        } else {
            found.column
        };
        Location::new(found.line + at.line - 1, column)
    };
    tokens
        .iter_mut()
        .for_each(|token| token.span = Span::new(shift(token.span.start), shift(token.span.end)));
}
