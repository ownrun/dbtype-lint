//! What the databases read in different ways. CockroachDB is close to PostgreSQL, and MariaDB to MySQL.

use sqlparser::ast::{
    BinaryLength, CharacterLength, ColumnOption, DataType, EnumMember, GeneratedAs, ObjectName,
    Statement,
};
use sqlparser::dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer};

use crate::Values;
use crate::sql::ValueType;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Database {
    /// It has the parser of PostgreSQL itself, so YugabyteDB is the same here.
    #[default]
    #[value(aliases = ["yugabyte", "yugabytedb"])]
    Postgres,
    Mysql,
    Sqlite,
    Mariadb,
    #[value(alias = "cockroachdb")]
    Cockroach,
}

/// What `=` does not see in two texts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Collation {
    pub ignores_capitals: bool,
    pub ignores_last_spaces: bool,
}

const CUT: &str = "char(n) ignores spaces at the end, use text or varchar";

impl Database {
    pub fn is_mysql(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }

    pub fn is_postgres(self) -> bool {
        matches!(self, Self::Postgres | Self::Cockroach)
    }

    fn dialect(self) -> &'static dyn Dialect {
        match self {
            Self::Postgres | Self::Cockroach => &PostgreSqlDialect {},
            Self::Mysql | Self::Mariadb => &MySqlDialect {},
            Self::Sqlite => &SQLiteDialect {},
        }
    }

    pub fn tokens(self, text: &str) -> Result<Vec<TokenWithSpan>, (Location, String)> {
        // Drizzle writes this between statements. MySQL has no comment that starts with `-->`.
        let text = text.replace("--> statement-breakpoint", "--  statement-breakpoint");
        let text = without_placeholders(&text);
        Tokenizer::new(self.dialect(), &text)
            .tokenize_with_location()
            .map_err(|err| (err.location, err.message))
    }

    pub fn parse(self, tokens: &[TokenWithSpan]) -> Result<Statement, ParserError> {
        Parser::new(self.dialect())
            .with_tokens_with_locations(self.readable(tokens))
            .parse_statement()
    }

    /// Whether the parser knows every word up to the end.
    pub fn reads_all(self, tokens: &[TokenWithSpan]) -> bool {
        let mut parser =
            Parser::new(self.dialect()).with_tokens_with_locations(self.readable(tokens));
        parser.parse_statement().is_ok() && parser.peek_token().token == Token::EOF
    }

    /// The statement in words that the parser knows.
    fn readable(self, tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
        let tokens: Vec<_> = tokens
            .iter()
            .filter(|token| !matches!(token.token, Token::Whitespace(_)))
            .cloned()
            .collect();
        match self {
            Self::Postgres => with_known_not_null(&without_lists(&tokens)),
            Self::Cockroach => cockroach_words(&tokens),
            Self::Mysql | Self::Mariadb => mysql_words(&tokens),
            Self::Sqlite => sqlite_words(&with_short_types(&tokens)),
        }
    }

    /// Whether a column can be NULL, from what its table says after its name. A column that the
    /// database computes depends on others.
    /// shortcut: in SQLite, a primary key of another type than INTEGER can be NULL too. Say so when
    /// somebody has such a column.
    pub fn takes_null<'a>(
        data_type: &DataType,
        options: impl Iterator<Item = &'a ColumnOption> + Clone,
    ) -> Option<bool> {
        let is_counted = data_type.to_string().to_lowercase().contains("serial");
        let refuses = |option: &ColumnOption| match option {
            ColumnOption::NotNull | ColumnOption::PrimaryKey(_) => true,
            // `GENERATED ALWAYS AS IDENTITY`
            ColumnOption::Generated {
                generation_expr, ..
            } => generation_expr.is_none(),
            ColumnOption::DialectSpecific(words) => words
                .iter()
                .any(|word| word.to_string().to_lowercase().starts_with("auto")),
            _ => false,
        };
        let is_computed = |option: &ColumnOption| matches!(option, ColumnOption::Generated { generation_expr, .. } if generation_expr.is_some());
        match is_counted || options.clone().any(refuses) {
            true => Some(false),
            false => (!options.clone().any(is_computed)).then_some(true),
        }
    }

    /// Whether a new row can leave the column out, though it is never NULL and has no default.
    /// shortcut: a key counts as filled, though only a number is. Look at its type when somebody
    /// leaves out a key with a text.
    pub fn fills<'a>(
        self,
        data_type: &DataType,
        mut options: impl Iterator<Item = &'a ColumnOption>,
    ) -> bool {
        let ty = data_type.to_string().to_lowercase();
        // An old MySQL gives the first `timestamp` a default.
        ty.contains("serial")
            || (self.is_mysql() && ty.starts_with("timestamp"))
            || options.any(|option| {
                !matches!(
                    option,
                    ColumnOption::Null
                        | ColumnOption::NotNull
                        | ColumnOption::Unique(_)
                        | ColumnOption::ForeignKey(_)
                        | ColumnOption::Check(_)
                        | ColumnOption::Comment(_)
                        | ColumnOption::Collation(_)
                        | ColumnOption::CharacterSet(_)
                )
            })
    }

    /// How the rules of a column compare texts.
    pub fn collation<'a>(
        self,
        options: impl Iterator<Item = &'a ColumnOption>,
        table: Option<&str>,
    ) -> Collation {
        let mut own = None;
        options.for_each(|option| match option {
            ColumnOption::Collation(name) => own = Some(plain_name(name)),
            ColumnOption::CharacterSet(name) if plain_name(name) == "binary" => {
                own = Some("binary".to_owned());
            }
            _ => {}
        });
        let name = own.as_deref().or(table);
        match self {
            // It has a type of its own, `citext`.
            Self::Postgres | Self::Cockroach => Collation::default(),
            Self::Mysql | Self::Mariadb => Collation {
                ignores_capitals: !name.is_some_and(|name| {
                    name == "binary" || name.ends_with("_bin") || name.ends_with("_cs")
                }),
                // shortcut: without a name it is the one of MySQL 8. Ask for it if somebody has an
                // older server and does not name it.
                ignores_last_spaces: name.map_or(self == Self::Mariadb, |name| {
                    name != "binary" && !name.contains("_0900_") && !name.contains("nopad")
                }),
            },
            Self::Sqlite => Collation {
                ignores_capitals: name == Some("nocase"),
                ignores_last_spaces: name == Some("rtrim"),
            },
        }
    }

    /// The type of the values, and whether there is a list of them.
    pub fn value_type(self, data_type: &DataType) -> (ValueType, bool) {
        match self {
            Self::Postgres => crate::sql::postgres_type(data_type),
            Self::Cockroach => match data_type {
                DataType::Int(_) | DataType::Integer(_) => {
                    (numbers(i64::MIN.into(), i64::MAX.into()), false)
                }
                DataType::String(length) => {
                    let length = length.and_then(|length| usize::try_from(length).ok());
                    (texts(Rule::length(0, length)), false)
                }
                DataType::Bytes(_) => (ValueType::Known(Values::Bytes(Bytes::any())), false),
                _ => crate::sql::postgres_type(data_type),
            },
            Self::Mysql | Self::Mariadb => (mysql_type(data_type), false),
            Self::Sqlite => (sqlite_type(data_type), false),
        }
    }
}

fn plain_name(name: &ObjectName) -> String {
    name.to_string()
        .replace(['"', '`', '\''], "")
        .to_lowercase()
}

/// The collation in the options after the columns of a table.
pub fn table_collation(options: &str) -> Option<String> {
    let text = options.to_lowercase().replace(['=', '\'', '"', '`'], " ");
    let mut words = text.split_whitespace();
    words.find(|word| *word == "collate")?;
    words.next().map(str::to_owned)
}

const fn texts(rule: Rule) -> ValueType {
    ValueType::Known(Values::Text(rule))
}

fn numbers(from: i128, to: i128) -> ValueType {
    ValueType::Known(Values::Number(Amounts::new([(from, to)])))
}

fn mysql_type(data_type: &DataType) -> ValueType {
    use DataType as Type;
    let signed = |bits: u32| numbers(-(1 << (bits - 1)), (1 << (bits - 1)) - 1);
    let unsigned = |bits: u32| numbers(0, (1 << bits) - 1);
    match data_type {
        Type::Enum(members, _) => {
            let words = members.iter().map(|member| match member {
                EnumMember::Name(word) | EnumMember::NamedValue(word, _) => word.clone(),
            });
            texts(Rule::listed(words))
        }
        Type::Varchar(length)
        | Type::Nvarchar(length)
        | Type::CharVarying(length)
        | Type::CharacterVarying(length) => texts(match length {
            Some(CharacterLength::IntegerLength { length, .. }) => {
                Rule::length(0, usize::try_from(*length).ok())
            }
            _ => Rule::any(),
        }),
        Type::Text | Type::MediumText | Type::LongText => texts(Rule::any()),
        Type::TinyText => ValueType::OddText("tinytext holds 255 bytes, use varchar"),
        Type::Char(_) | Type::Character(_) => ValueType::OddText(CUT),
        Type::TinyInt(_) | Type::Bool | Type::Boolean => signed(8),
        Type::TinyIntUnsigned(_) => unsigned(8),
        Type::SmallInt(_) | Type::Int2(_) => signed(16),
        Type::SmallIntUnsigned(_) | Type::Int2Unsigned(_) => unsigned(16),
        Type::MediumInt(_) => signed(24),
        Type::MediumIntUnsigned(_) => unsigned(24),
        Type::Int(_) | Type::Integer(_) | Type::Int4(_) => signed(32),
        Type::IntUnsigned(_) | Type::IntegerUnsigned(_) | Type::Int4Unsigned(_) => unsigned(32),
        Type::BigInt(_) | Type::Int8(_) => signed(64),
        Type::BigIntUnsigned(_) | Type::Int8Unsigned(_) => unsigned(64),
        Type::Varbinary(Some(BinaryLength::IntegerLength { length })) => {
            let length = Amounts::new([(0, i128::from(*length))]);
            ValueType::Known(Values::Bytes(Bytes::length(&length)))
        }
        Type::Blob(_) | Type::MediumBlob | Type::LongBlob => {
            ValueType::Known(Values::Bytes(Bytes::any()))
        }
        _ => ValueType::Other,
    }
}

/// SQLite looks for words in the name of the type, and does not know lengths.
fn sqlite_type(data_type: &DataType) -> ValueType {
    let name = data_type.to_string().to_uppercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["INT"]) {
        numbers(i64::MIN.into(), i64::MAX.into())
    } else if has(&["CHAR", "CLOB", "TEXT"]) {
        texts(Rule::any())
    } else if has(&["BLOB"]) {
        ValueType::Known(Values::Bytes(Bytes::any()))
    } else {
        ValueType::Other
    }
}

/// Before one of these, `$` finds the end of the text. The last one of `\r\n` counts with the first.
const LINE_ENDS: &str = r"\n\x0B\x0C\r\x{85}\x{2028}\x{2029}";

/// A pattern of MySQL in the words of `regex_syntax`, and whether it has a `$`. That accepts a line end
/// after the text, if `takes_line`. Nothing if the linter does not know a part.
///
/// shortcut: `^[^\n]+$` refuses `\r\n` and is read as if it did not. Look at the character before `$` if
/// a rule about `\r` ever matters.
pub fn mysql_pattern(text: &str, takes_line: bool, is_maria: bool) -> Option<(String, bool)> {
    // MariaDB has the patterns of Perl, MySQL those of ICU.
    // shortcut: before PCRE2 10.43, `\w` has no marks. Look at the version if a rule about them matters.
    let line_ends = if is_maria { r"\n" } else { LINE_ENDS };
    let (letters, numbers, small, large) = match is_maria {
        true => (r"\p{L}", r"\p{N}", r"\p{Ll}", r"\p{Lu}"),
        false => (
            r"\p{Alphabetic}",
            r"\p{Nd}",
            r"\p{Lowercase}",
            r"\p{Uppercase}",
        ),
    };
    let mut found = String::new();
    let mut has_end = false;
    let mut is_in_set = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let is_count = !is_in_set && matches!(c, '*' | '+' | '?' | '}');
        match c {
            '\\' => match chars.next()? {
                'd' => found.push_str(r"\p{Nd}"),
                'D' => found.push_str(r"\P{Nd}"),
                'w' if is_maria => found.push_str(r"[\p{L}\p{N}\p{Mn}\p{Pc}]"),
                'W' if is_maria => found.push_str(r"[^\p{L}\p{N}\p{Mn}\p{Pc}]"),
                'u' if is_maria => return None,
                c @ ('w' | 'W' | 's' | 'S' | 'n' | 'r' | 't' | 'f' | 'x' | 'u' | 'A' | 'z') => {
                    found.extend(['\\', c]);
                }
                c if c.is_ascii_punctuation() => {
                    found.push_str(&regex_syntax::escape(&c.to_string()));
                }
                _ => return None,
            },
            '[' if is_in_set => {
                // `[[:alpha:]]`
                let rest: String = chars.clone().collect();
                let (name, _) = rest.strip_prefix(':')?.split_once(":]")?;
                match name {
                    "alpha" => found.push_str(letters),
                    "digit" => found.push_str(r"\p{Nd}"),
                    "alnum" => found.extend([letters, numbers]),
                    "lower" => found.push_str(small),
                    "upper" => found.push_str(large),
                    _ => return None,
                }
                chars.nth(name.len() + 2);
            }
            '[' => {
                is_in_set = true;
                found.push('[');
                found.extend(chars.next_if_eq(&'^'));
            }
            ']' if is_in_set => {
                is_in_set = false;
                found.push(']');
            }
            // Sets that are put together.
            '-' | '&' if is_in_set && chars.peek() == Some(&c) => return None,
            '&' | '~' if is_in_set => found.extend(['\\', c]),
            '.' if !is_in_set => found.push_str(&format!("[^{line_ends}]")),
            '$' if !is_in_set => {
                has_end = true;
                if takes_line {
                    found.push_str(&match is_maria {
                        true => r"\n?".to_owned(),
                        false => format!(r"(?:\r\n|[{line_ends}])?"),
                    });
                }
                found.push('$');
            }
            '(' if !is_in_set && chars.peek() == Some(&'?') => {
                chars.next();
                chars.next_if_eq(&':')?;
                found.push_str("(?:");
            }
            // `a++` takes all it can and gives nothing back.
            _ if is_count && chars.peek() == Some(&'+') => return None,
            c => found.push(c),
        }
    }
    Some((found, has_end))
}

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
fn cockroach_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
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

/// Flyway puts the name of a schema into `${schema}.orders`, and templates of Go into
/// `{{ .Schema }}.orders`. The places stay the same.
fn without_placeholders(text: &str) -> String {
    let text = without_names(text, ("${", "}."), "_-:.");
    without_names(&text, ("{{", "}}."), "_-:. \"")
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
        let named = after.split_once(end).filter(|(name, _)| is_name(name));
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
fn without_lists(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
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
fn with_known_not_null(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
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

fn mysql_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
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

/// SQLite takes any words for a type, such as `UNSIGNED BIG INT`. The parser gets one word that means
/// the same.
fn with_short_types(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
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
    let is_plain = |token: &&TokenWithSpan| keyword(token).is_some() && !is_end(token);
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

fn sqlite_words(tokens: &[TokenWithSpan]) -> Vec<TokenWithSpan> {
    let mut kept: Vec<TokenWithSpan> = Vec::new();
    for token in tokens {
        let words = |words: &[&str]| -> Vec<_> {
            let words = words.iter();
            words
                .map(|word| with(token, Token::make_keyword(word)))
                .collect()
        };
        if is_word(token, "GLOB") && kept.last().is_some_and(|token| is_word(token, "NOT")) {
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
/// `GENERATED ALWAYS`, where only the database gives the value.
pub fn is_computed<'a>(mut options: impl Iterator<Item = &'a ColumnOption>) -> bool {
    options.any(|option| match option {
        ColumnOption::Generated { generated_as, .. } => *generated_as != GeneratedAs::ByDefault,
        _ => false,
    })
}
