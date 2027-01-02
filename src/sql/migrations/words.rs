//! What the words of a statement or of a script say, without the parser.

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, TokenWithSpan};

use crate::sql::MODIFIERS;
use crate::sql::database::{is_word, keyword};

const OBJECTS: &[Keyword] = &[Keyword::TABLE, Keyword::TYPE, Keyword::DOMAIN];

const VERBS: &[Keyword] = &[
    Keyword::CREATE,
    Keyword::ALTER,
    Keyword::DROP,
    Keyword::RENAME,
];

/// The words after `ALTER TABLE` that can change which values are accepted.
const CHANGES: &[Keyword] = &[
    Keyword::ADD,
    Keyword::DROP,
    Keyword::RENAME,
    Keyword::TYPE,
    Keyword::DEFAULT,
    Keyword::MODIFY,
    Keyword::CHANGE,
];

/// Where a statement about a table or a type starts.
pub(super) fn start(tokens: &[TokenWithSpan]) -> Option<usize> {
    let words: Vec<_> = tokens
        .iter()
        .enumerate()
        .filter_map(|(at, token)| Some((at, keyword(token)?)))
        .filter(|(_, word)| !MODIFIERS.contains(word))
        .collect();
    words.windows(2).find_map(|pair| match pair {
        [(at, verb), (_, object)] if VERBS.contains(verb) && OBJECTS.contains(object) => Some(*at),
        _ => None,
    })
}

/// The number of tokens in `ALTER TABLE IF EXISTS ONLY app.users`.
pub(super) fn head_length(tokens: &[TokenWithSpan]) -> usize {
    let skipped = [Keyword::IF, Keyword::EXISTS, Keyword::ONLY];
    let mut at = 2;
    while tokens
        .get(at)
        .and_then(keyword)
        .is_some_and(|word| skipped.contains(&word))
    {
        at += 1;
    }
    while tokens
        .get(at + 1)
        .is_some_and(|token| token.token == Token::Period)
    {
        at += 2;
    }
    (at + 1).min(tokens.len())
}

/// Whether a change that the parser does not know can be about values. Keys and the time of a check
/// are not.
/// shortcut: after `ALTER COLUMN id DROP IDENTITY`, the column still counts as filled. Change it there if
/// somebody misses a line about an `INSERT` without it.
pub(super) fn can_change(operation: &[TokenWithSpan]) -> bool {
    let words: Vec<_> = operation.iter().filter_map(keyword).collect();
    let keys = [
        Keyword::KEY,
        Keyword::INDEX,
        Keyword::PRIMARY,
        Keyword::UNIQUE,
        Keyword::FULLTEXT,
        Keyword::SPATIAL,
        Keyword::PARTITION,
    ];
    match words[..] {
        _ if words.contains(&Keyword::ENFORCED) => true,
        [Keyword::ADD | Keyword::DROP | Keyword::RENAME, next, ..] if keys.contains(&next) => false,
        [Keyword::ALTER, Keyword::CONSTRAINT | Keyword::INDEX, ..] => false,
        [Keyword::ALTER, .., Keyword::DROP, Keyword::IDENTITY]
        | [
            Keyword::ALTER,
            ..,
            Keyword::DROP,
            Keyword::IDENTITY,
            Keyword::IF,
            Keyword::EXISTS,
        ] => false,
        _ => words.iter().any(|word| CHANGES.contains(word)),
    }
}

/// The names in `IF NOT EXISTS (SELECT ... FROM pg_type WHERE typname = 'mood')`.
pub(super) fn names_if_missing(condition: &[TokenWithSpan]) -> Vec<&str> {
    let end = start(condition).unwrap_or(condition.len());
    let condition = &condition[..end];
    let words: Vec<_> = condition.iter().filter_map(keyword).collect();
    let is_not = words
        .windows(3)
        .find(|words| words[0] == Keyword::IF)
        .is_some_and(|words| words[1..] == [Keyword::NOT, Keyword::EXISTS]);
    let is_catalog = condition.iter().any(|token| match &token.token {
        Token::Word(word) => {
            let word = word.value.to_lowercase();
            word.starts_with("pg_") || word == "information_schema"
        }
        _ => false,
    });
    if !is_not || !is_catalog || words.contains(&Keyword::OR) {
        return Vec::new();
    }
    let texts = condition.iter().filter_map(|token| match &token.token {
        Token::SingleQuotedString(name) => Some(name.as_str()),
        _ => None,
    });
    texts.collect()
}

/// Texts that a script runs, such as `ALTER TABLE %I DROP CONSTRAINT x`. The result says whether they
/// change a table or a type, or only create one.
pub(super) fn dynamic_change(texts: &str) -> Option<Keyword> {
    let words: Vec<_> = texts
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != ';')
        .flat_map(|word| word.split_inclusive(';'))
        .map(str::to_uppercase)
        .filter(|word| !word.is_empty())
        .collect();
    let object = |word: &str| matches!(word, "TABLE" | "TYPE" | "DOMAIN");
    let mut found = None;
    for (at, pair) in words.windows(2).enumerate() {
        let rest = || {
            let rest = words.iter().skip(at + 2);
            rest.take_while(|word| !word.contains(';'))
        };
        let is_change = |word: &String| {
            let changes = [
                "ADD", "DROP", "RENAME", "TYPE", "DEFAULT", "MODIFY", "CHANGE",
            ];
            changes.contains(&word.as_str())
        };
        match (pair[0].as_str(), object(&pair[1])) {
            ("DROP", true) => return Some(Keyword::ALTER),
            ("ALTER", true) if rest().any(is_change) => return Some(Keyword::ALTER),
            ("CREATE", true) if !rest().any(|word| word == "PARTITION") => {
                found = Some(Keyword::CREATE);
            }
            _ => {}
        }
    }
    found
}

/// A script that looks up foreign keys, to drop them and to add others. They have no rule for values.
pub(super) fn is_about_keys(texts: &[&str]) -> bool {
    let looks_up = |names: [&str; 2]| texts.iter().any(|text| names.contains(text));
    let all = texts.join(" ").to_uppercase();
    let mut words = all.split(|c: char| !c.is_alphanumeric() && c != '_');
    looks_up(["f", "FOREIGN KEY"])
        && !looks_up(["c", "CHECK"])
        && !words
            .any(|word| ["CHECK", "COLUMN", "RENAME", "TYPE", "DOMAIN", "DEFAULT"].contains(&word))
        && !all.contains("DROP TABLE")
}

/// Where `IF EXISTS` or `IF NOT EXISTS` is. MariaDB has it for each change of a table, and the parser
/// does not know that.
pub(super) fn condition(tokens: &[TokenWithSpan]) -> Option<usize> {
    let is_it = |pair: &[TokenWithSpan]| {
        is_word(&pair[0], "IF") && (is_word(&pair[1], "EXISTS") || is_word(&pair[1], "NOT"))
    };
    tokens.windows(2).position(is_it)
}

/// The name in a statement such as `ALTER TABLE IF EXISTS ONLY app.users`.
pub fn name_of(tokens: &[TokenWithSpan]) -> String {
    let skipped = [Keyword::IF, Keyword::NOT, Keyword::EXISTS, Keyword::ONLY];
    let words = tokens
        .iter()
        .filter(|token| !matches!(token.token, Token::Whitespace(_)))
        .skip_while(|token| !keyword(token).is_some_and(|word| OBJECTS.contains(&word)))
        .skip(1)
        .skip_while(|token| keyword(token).is_some_and(|word| skipped.contains(&word)));
    first_name(words)
}

/// `events` and `events_2026` in `ALTER TABLE events ATTACH PARTITION events_2026`.
pub fn attached(tokens: &[TokenWithSpan]) -> Option<(String, String)> {
    let words = tokens
        .iter()
        .filter(|token| !matches!(token.token, Token::Whitespace(_)));
    let mut start = words.clone().filter_map(keyword);
    let is_table = start.next() == Some(Keyword::ALTER) && start.next() == Some(Keyword::TABLE);
    let mut words = words.skip_while(|token| !is_word(token, "ATTACH")).skip(1);
    let is_part = is_table && words.next().and_then(keyword) == Some(Keyword::PARTITION);
    is_part.then(|| (name_of(tokens), first_name(words)))
}

fn first_name<'a>(words: impl Iterator<Item = &'a TokenWithSpan>) -> String {
    let mut words = words
        .take_while(|token| matches!(token.token, Token::Word(_) | Token::Period))
        .peekable();
    let mut name = String::new();
    while let Some(token) = words.next() {
        if let Token::Word(word) = &token.token {
            name.push_str(&word.value.to_lowercase());
        }
        match words.next_if(|token| token.token == Token::Period) {
            Some(_) => name.push('.'),
            None => break,
        }
    }
    name.strip_prefix("public.").unwrap_or(&name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_a_script_runs_is_read() {
        let alter = Some(Keyword::ALTER);
        assert_eq!(dynamic_change("ALTER TABLE %I DROP CONSTRAINT x"), alter);
        assert_eq!(dynamic_change("ALTER TABLE  ||  ADD COLUMN x"), alter);
        assert_eq!(dynamic_change("DROP TYPE %I"), alter);
        assert_eq!(
            dynamic_change("CREATE TYPE %I AS ENUM"),
            Some(Keyword::CREATE)
        );
        // The change after the semicolon is no change of a table.
        let policy = "ALTER TABLE %I ENABLE ROW LEVEL SECURITY; DROP POLICY x ON %I";
        assert_eq!(dynamic_change(policy), None);
        assert_eq!(dynamic_change("CREATE TABLE %I PARTITION OF x"), None);
    }
}
