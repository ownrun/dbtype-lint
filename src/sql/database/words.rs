//! Words that the parser does not know, in ones that it knows.

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, TokenWithSpan, Whitespace};

pub fn keyword(token: &TokenWithSpan) -> Option<Keyword> {
    match &token.token {
        Token::Word(word) if word.quote_style.is_none() => Some(word.keyword),
        _ => None,
    }
}

pub fn is_word(token: &TokenWithSpan, text: &str) -> bool {
    match &token.token {
        Token::Word(word) => word.quote_style.is_none() && word.value.eq_ignore_ascii_case(text),
        _ => false,
    }
}

fn with(token: &TokenWithSpan, new: Token) -> TokenWithSpan {
    TokenWithSpan {
        token: new,
        span: token.span,
    }
}

/// CockroachDB shows a table with `'new':::STRING`, `FAMILY "primary" (id)` and `INDEX name (id ASC)`,
/// which say nothing about the values.
pub(super) fn cockroach_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut at = 0;
    let is = |at: usize, wanted: &Token| tokens.get(at).is_some_and(|one| one.token == *wanted);
    // The place behind the bracket that closes the one here.
    let behind = |at: usize| {
        let mut depth = 0;
        let end = tokens.iter().skip(at).position(|one| {
            match one.token {
                Token::LParen => depth += 1,
                Token::RParen => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        end.map_or(tokens.len(), |end| at + end + 1)
    };
    while at < tokens.len() {
        if is(at, &Token::DoubleColon) && is(at + 1, &Token::Colon) {
            at += 3;
            if is(at, &Token::LParen) {
                at = behind(at);
            }
            if is(at, &Token::LBracket) {
                at += 2;
            }
            continue;
        }
        let word = |at: usize, text: &str| tokens.get(at).is_some_and(|one| is_word(one, text));
        if word(at, "NOT") && word(at + 1, "VISIBLE") {
            at += 2;
            continue;
        }
        let first = at + 1 + usize::from(word(at + 1, "UNIQUE") || word(at + 1, "INVERTED"));
        if is(at, &Token::Comma) && (word(first, "INDEX") || word(first, "FAMILY")) {
            // Up to the next part of the table.
            at = first;
            while at < tokens.len() && !is(at, &Token::Comma) && !is(at, &Token::RParen) {
                at = if is(at, &Token::LParen) {
                    behind(at)
                } else {
                    at + 1
                };
            }
            continue;
        }
        kept.push(tokens[at].clone());
        at += 1;
    }
    kept
}

/// The words before the name of a table.
const BEFORE_TABLE: &[&str] = &[
    "TABLE",
    "EXISTS",
    "ONLY",
    "REFERENCES",
    "FROM",
    "JOIN",
    "INTO",
    "UPDATE",
];

/// Flyway puts the name of a schema into `${schema}.orders`, and templates of Go into
/// `{{ .Schema }}.orders`. In quotes, as in `"{{ .Schema }}".orders`, it can also be a table in a
/// query, so that only counts where a table has to be. The places stay the same.
pub(super) fn without_placeholders(text: &str) -> String {
    let text = without_names(text, ("\"${", "}\"."), "_-:.");
    let text = without_names(&text, ("${", "}."), "_-:.");
    let text = without_names(&text, ("\"{{", "}}\"."), "_-:. \"");
    without_names(&text, ("{{", "}}."), "_-:. \"")
}

/// Commands that say which statements run. Those behind them stay unread.
const CHOICES: &[&str] = &["if", "elif", "else"];

/// Without the lines for `psql`, such as `\ir other.sql`. It also takes such a line out of a longer text,
/// so this is only for what cannot be read otherwise.
pub(super) fn without_lines(text: &str) -> String {
    let is_command = |line: &str| {
        let name = line.trim_start().strip_prefix('\\');
        let name = name.and_then(|name| name.split_whitespace().next());
        name.is_some_and(|name| {
            name.starts_with(|c: char| c.is_ascii_lowercase()) && !CHOICES.contains(&name)
        })
    };
    let lines = text.split_inclusive('\n');
    lines
        .map(|line| if is_command(line) { "\n" } else { line })
        .collect()
}

/// Without the lines for `psql`. `\gexec` and others like it end a statement.
pub(super) fn without_commands(tokens: Vec<TokenWithSpan>) -> Vec<TokenWithSpan> {
    let is_end = |token: &TokenWithSpan| {
        matches!(
            token.token,
            Token::Whitespace(Whitespace::Newline | Whitespace::SingleLineComment { .. })
        )
    };
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut tokens = tokens.into_iter().peekable();
    let mut is_start = true;
    while let Some(token) = tokens.next() {
        let name = tokens
            .peek()
            .filter(|_| is_start && token.token == Token::Backslash);
        let name = name.and_then(|next| match &next.token {
            Token::Word(word) if !CHOICES.contains(&word.value.as_str()) => Some(&word.value),
            _ => None,
        });
        if let Some(name) = name {
            if name.starts_with('g') {
                kept.push(with(&token, Token::SemiColon));
            }
            while tokens.next_if(|next| !is_end(next)).is_some() {}
            continue;
        }
        is_start = is_end(&token) || (is_start && matches!(token.token, Token::Whitespace(_)));
        kept.push(token);
    }
    kept
}

/// `CREATE DOMAIN name text`, where `AS` can be missing.
pub(super) fn with_domain_as(mut tokens: Vec<TokenWithSpan>) -> Vec<TokenWithSpan> {
    let words = [0, 1].map(|at| tokens.get(at).and_then(keyword));
    if words != [Some(Keyword::CREATE), Some(Keyword::DOMAIN)] {
        return tokens;
    }
    let mut at = 3;
    while tokens.get(at).is_some_and(|one| one.token == Token::Period) {
        at += 2;
    }
    if let Some(next) = tokens.get(at).filter(|next| !is_word(next, "AS")) {
        let word = with(next, Token::make_keyword("AS"));
        tokens.insert(at, word);
    }
    tokens
}

/// `others` are the characters that a name can have next to letters and digits.
fn without_names(text: &str, (start, end): (&str, &str), others: &str) -> String {
    let mut kept = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(start) {
        kept.push_str(before);
        let is_name = |name: &&str| {
            name.chars()
                .all(|c| c.is_alphanumeric() || others.contains(c))
        };
        let last = before.split_whitespace().next_back().unwrap_or_default();
        let is_schema = !start.starts_with('"')
            || BEFORE_TABLE
                .iter()
                .any(|word| last.eq_ignore_ascii_case(word));
        let named = after.split_once(end);
        let named = named.filter(|(name, _)| is_schema && is_name(name));
        rest = match named {
            Some((name, after)) => {
                let width = start.len() + name.chars().count() + end.len();
                kept.extend(std::iter::repeat_n(' ', width));
                after
            }
            None => {
                kept.push_str(start);
                after
            }
        };
    }
    kept + rest
}

/// `ON DELETE SET NULL (one, two)`, which the parser reads as if it had no list, and `AS IDENTITY
/// (SEQUENCE NAME ids)`, as `pg_dump` writes it, which it cannot read.
/// shortcut: these columns are taken as never emptied. Keep the list when somebody has one with a
/// column that is `NOT NULL`.
pub(super) fn without_lists(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let word = |more: usize, text: &str| {
            let token = tokens.get(at + more);
            token.is_some_and(|token| is_word(token, text))
        };
        let has_list = word(0, "DELETE")
            && word(1, "SET")
            && (word(2, "NULL") || word(2, "DEFAULT"))
            && tokens
                .get(at + 3)
                .is_some_and(|one| one.token == Token::LParen);
        let has_options = word(0, "IDENTITY")
            && tokens
                .get(at + 1)
                .is_some_and(|one| one.token == Token::LParen);
        kept.push(token.clone());
        at += 1;
        if has_list {
            kept.push(with(token, Token::make_keyword("NO")));
            kept.push(with(token, Token::make_keyword("ACTION")));
        }
        if has_list || has_options {
            let rest = tokens.iter().skip(at);
            let list = rest.take_while(|one| one.token != Token::RParen).count();
            at += list + 1;
        }
    }
    kept
}

/// PostgreSQL 18 writes `CONSTRAINT name NOT NULL column` between the columns, which the parser does
/// not know. A primary key says the same about NULL, and nothing about other values.
pub(super) fn with_known_not_null(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let rest = &tokens[at..];
        let word = |at: usize| rest.get(at).and_then(keyword);
        let is_named = word(1) == Some(Keyword::CONSTRAINT);
        let named = if is_named { 2 } else { 0 };
        let is_rule = rest[0].token == Token::Comma
            && word(named + 1) == Some(Keyword::NOT)
            && word(named + 2) == Some(Keyword::NULL)
            && matches!(
                rest.get(named + 3).map(|token| &token.token),
                Some(Token::Word(_))
            )
            && matches!(
                rest.get(named + 4).map(|token| &token.token),
                Some(Token::Comma | Token::RParen)
            );
        if is_rule {
            let span = rest[0].span;
            let word = |token: Token| TokenWithSpan { token, span };
            kept.extend([
                rest[0].clone(),
                word(Token::make_keyword("PRIMARY")),
                word(Token::make_keyword("KEY")),
                word(Token::LParen),
                rest[named + 3].clone(),
                word(Token::RParen),
            ]);
            at += named + 4;
        } else {
            kept.push(rest[0].clone());
            at += 1;
        }
    }
    kept
}

/// How many brackets this opens.
const fn opened(token: &TokenWithSpan) -> i32 {
    match token.token {
        Token::LParen => 1,
        Token::RParen => -1,
        _ => 0,
    }
}

/// The parts between the commas that are not in brackets.
pub fn parts(tokens: &[TokenWithSpan]) -> Vec<&[TokenWithSpan]> {
    let mut depth = 0_i32;
    tokens
        .split(|token| {
            depth += opened(token);
            depth == 0 && token.token == Token::Comma
        })
        .collect()
}

/// `COMMENT "text"` and `COMMENT = "text"` with single quotes, the only ones that the parser takes there.
/// In a query, `comment` is a column.
pub(super) fn with_plain_comments(mut tokens: Vec<TokenWithSpan>) -> Vec<TokenWithSpan> {
    let first = tokens.first().and_then(keyword);
    if !matches!(first, Some(Keyword::CREATE | Keyword::ALTER)) {
        return tokens;
    }
    for at in 1..tokens.len() {
        let is_equal = at > 1 && tokens[at - 1].token == Token::Eq;
        let word = &tokens[if is_equal { at - 2 } else { at - 1 }];
        if keyword(word) == Some(Keyword::COMMENT)
            && let Token::DoubleQuotedString(text) = &tokens[at].token
        {
            tokens[at].token = Token::SingleQuotedString(text.clone());
        }
    }
    tokens
}

/// `!(a = 1)` without more behind it, as `!(a) = 1` compares the result of `!(a)`.
fn is_whole(rest: &[TokenWithSpan]) -> bool {
    let mut depth = 0;
    let end = rest.iter().position(|token| {
        depth += opened(token);
        depth == 0
    });
    let Some(end) = end.filter(|end| *end > 0) else {
        return false;
    };
    rest.get(end + 1).is_none_or(|next| {
        next.token == Token::RParen || matches!(keyword(next), Some(Keyword::AND | Keyword::OR))
    })
}

pub(super) fn mysql_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let is_create = tokens.first().and_then(keyword) == Some(Keyword::CREATE);
    let is_alter = tokens.first().and_then(keyword) == Some(Keyword::ALTER);
    let mut depth = 0_i32;
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        depth += opened(token);
        // `PARTITION BY` after the columns, and `WITH SYSTEM VERSIONING` of MariaDB.
        let is_system = tokens
            .get(at + 1)
            .is_some_and(|next| is_word(next, "SYSTEM"));
        let is_end =
            keyword(token) == Some(Keyword::PARTITION) || (is_word(token, "WITH") && is_system);
        if is_create && depth == 0 && is_end {
            break;
        }
        let before = kept.last().and_then(keyword);
        // `cast(name AS char charset utf8mb4)`
        if depth > 1 && before == Some(Keyword::CHAR) && is_word(token, "charset") {
            at += 2;
            continue;
        }
        let next = |count: usize| tokens.get(at + count).and_then(keyword);
        // `varchar(9) CHARACTER SET binary` is `varbinary(9)`.
        let length = match (keyword(token), next(1)) {
            (Some(Keyword::CHARSET), Some(Keyword::BINARY)) => 2,
            (Some(Keyword::CHARACTER), Some(Keyword::SET)) if next(2) == Some(Keyword::BINARY) => 3,
            _ => 0,
        };
        let is_text = |token: &&mut TokenWithSpan| {
            matches!(keyword(token), Some(Keyword::VARCHAR | Keyword::TEXT))
        };
        let mut last = kept.iter_mut().rev().take(4).filter(|_| length > 0);
        if let Some(name) = last.find(is_text) {
            let is_long = keyword(name) == Some(Keyword::TEXT);
            name.token = Token::make_keyword(if is_long { "BLOB" } else { "VARBINARY" });
            at += length;
            continue;
        }
        // The rule stays, but MySQL does not ask it.
        let is_off = [next(1), next(3), next(4)];
        if keyword(token) == Some(Keyword::ALTER)
            && at > 0
            && matches!(is_off[0], Some(Keyword::CHECK | Keyword::CONSTRAINT))
            && is_off[1..] == [Some(Keyword::NOT), Some(Keyword::ENFORCED)]
        {
            kept.push(with(token, Token::make_keyword("DROP")));
            kept.push(with(token, Token::make_keyword("CONSTRAINT")));
            kept.push(tokens[at + 2].clone());
            at += 5;
            continue;
        }
        // MariaDB writes `NOT` and `%` like this into a dump.
        let is_value = |token: &TokenWithSpan| match &token.token {
            Token::Word(word) => word.quote_style.is_some() || word.keyword == Keyword::NoKeyword,
            token => matches!(token, Token::RParen | Token::Number(..)),
        };
        let sign = match token.token {
            Token::ExclamationMark if is_whole(&tokens[at + 1..]) => {
                Some(Token::make_keyword("NOT"))
            }
            _ => (is_word(token, "MOD") && kept.last().is_some_and(is_value)).then_some(Token::Mod),
        };
        if let Some(sign) = sign {
            kept.push(with(token, sign));
            at += 1;
            continue;
        }
        let other = match keyword(token) {
            Some(Keyword::CHECK) => Some("CONSTRAINT"),
            // The parser takes KEY for a column.
            Some(Keyword::KEY) => Some("INDEX"),
            _ => None,
        };
        // MariaDB has this word for a computed column too.
        if is_word(token, "PERSISTENT") && at > 0 && tokens[at - 1].token == Token::RParen {
            kept.push(with(token, Token::make_keyword("STORED")));
            at += 1;
            continue;
        }
        if let Some(word) = other.filter(|_| is_alter && before == Some(Keyword::DROP)) {
            kept.push(with(token, Token::make_keyword(word)));
            at += 1;
            continue;
        }
        // `RENAME new_name` is `RENAME TO new_name`.
        let others = ["TO", "AS", "COLUMN", "INDEX", "KEY", "CONSTRAINT"];
        let is_name = |next: &TokenWithSpan| {
            matches!(next.token, Token::Word(_)) && !others.iter().any(|word| is_word(next, word))
        };
        // PostgreSQL has `RENAME old TO new` for a column.
        let is_all = tokens.get(at + 2).is_none_or(|t| !is_word(t, "TO"));
        if is_alter && is_word(token, "RENAME") && is_all && tokens.get(at + 1).is_some_and(is_name)
        {
            kept.push(token.clone());
            kept.push(with(token, Token::make_keyword("TO")));
            at += 1;
            continue;
        }
        // `ADD (a int, b int)` is `ADD a int, ADD b int`.
        let is_list = is_alter
            && depth == 1
            && token.token == Token::LParen
            && match before {
                Some(Keyword::ADD) => true,
                Some(Keyword::COLUMN) => {
                    let index = kept.len().checked_sub(2);
                    index.and_then(|index| keyword(&kept[index])) == Some(Keyword::ADD)
                }
                _ => false,
            };
        if is_list {
            let mut open = 0;
            let end = tokens[at..].iter().position(|token| {
                open += opened(token);
                open == 0
            });
            let end = at + end.unwrap_or(tokens.len() - at);
            for (index, part) in parts(&tokens[at + 1..end]).into_iter().enumerate() {
                if index > 0 {
                    kept.push(with(token, Token::Comma));
                    kept.push(with(token, Token::make_keyword("ADD")));
                }
                kept.extend(part.iter().cloned());
            }
            depth = 0;
            at = end + 1;
            continue;
        }
        kept.push(token.clone());
        at += 1;
    }
    kept
}

/// SQLite takes any words for a type, such as `UNSIGNED BIG INT` or `FLOAT[512]`, where `[512]` is a
/// word in quotes. The parser gets one word that means the same.
pub(super) fn with_short_types(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    const ENDS: &[&str] = &[
        "CONSTRAINT",
        "PRIMARY",
        "NOT",
        "NULL",
        "UNIQUE",
        "CHECK",
        "DEFAULT",
        "COLLATE",
        "REFERENCES",
        "GENERATED",
        "AS",
        "FOREIGN",
    ];
    let is_end = |token: &TokenWithSpan| ENDS.iter().any(|word| is_word(token, word));
    let is_plain = |token: &&TokenWithSpan| matches!(token.token, Token::Word(_)) && !is_end(token);
    let is_create = tokens.first().and_then(keyword) == Some(Keyword::CREATE);
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut depth = 0_i32;
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let before = kept.last();
        let is_column = if is_create {
            depth == 1 && before.is_some_and(|t| matches!(t.token, Token::LParen | Token::Comma))
        } else {
            let names: Vec<_> = kept.iter().rev().take(2).collect();
            let is_added = |at: usize| names.get(at).is_some_and(|t| is_word(t, "ADD"));
            (is_added(0) && !is_word(token, "COLUMN"))
                || (is_added(1) && before.is_some_and(|t| is_word(t, "COLUMN")))
        };
        depth += opened(token);
        kept.push(token.clone());
        at += 1;
        if !is_column || is_end(token) {
            continue;
        }
        let words: Vec<_> = tokens[at..].iter().take_while(is_plain).collect();
        if words.len() > 1 {
            let name: Vec<_> = words.iter().map(|word| word.token.to_string()).collect();
            let name = name.concat().to_uppercase();
            let known = [
                ("INT", "INTEGER"),
                ("CHAR", "TEXT"),
                ("CLOB", "TEXT"),
                ("TEXT", "TEXT"),
                ("BLOB", "BLOB"),
            ];
            let found = known.iter().find(|(part, _)| name.contains(part));
            let word = found.map_or("NUMERIC", |(_, word)| word);
            kept.push(with(words[0], Token::make_keyword(word)));
            at += words.len();
        }
    }
    kept
}

/// SQLite needs no comma between two rules of a table, such as `UNIQUE (a) FOREIGN KEY (b) ...`. It
/// needs the one behind the last column.
pub(super) fn with_commas(tokens: Vec<TokenWithSpan>) -> Vec<TokenWithSpan> {
    const STARTS: &[&str] = &["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"];
    if tokens.first().and_then(keyword) != Some(Keyword::CREATE) {
        return tokens;
    }
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    let mut depth = 0_i32;
    let mut is_rule = false;
    // `UNIQUE` in `CONSTRAINT one UNIQUE (a)` starts no other rule.
    let mut has_brackets = false;
    for token in tokens {
        let before = kept.last().map(|token| &token.token);
        let is_first = matches!(before, Some(Token::LParen | Token::Comma));
        let is_start = depth == 1 && STARTS.iter().any(|word| is_word(&token, word));
        if depth == 1 && is_first {
            is_rule = is_start;
            has_brackets = false;
        } else if is_start && is_rule && has_brackets {
            kept.push(with(&token, Token::Comma));
            has_brackets = false;
        }
        has_brackets |= token.token == Token::RParen;
        depth += opened(&token);
        kept.push(token);
    }
    kept
}

pub(super) fn sqlite_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    for token in tokens {
        let words = |words: &[&str]| -> Vec<_> {
            let words = words.iter();
            words
                .map(|word| with(token, Token::make_keyword(word)))
                .collect()
        };
        // `ALTER TABLE main.users` is about `users`.
        let is_main = token.token == Token::Period
            && matches!(&kept[..], [.., before, name] if is_word(name, "main")
                && BEFORE_TABLE.iter().any(|word| is_word(before, word)));
        if is_main {
            kept.pop();
        } else if is_word(token, "GLOB") && kept.last().is_some_and(|token| is_word(token, "NOT")) {
            // The parser only knows `NOT LIKE`. SQLite has no operator `!~`, so it can stand for this.
            kept.pop();
            kept.push(with(token, Token::ExclamationMarkTilde));
        } else if is_word(token, "ISNULL") {
            kept.extend(words(&["IS", "NULL"]));
        } else if is_word(token, "NOTNULL") {
            kept.extend(words(&["IS", "NOT", "NULL"]));
        } else {
            kept.push(token.clone());
        }
    }
    kept
}
