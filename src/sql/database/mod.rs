//! What the databases read in different ways. CockroachDB is close to PostgreSQL, and MariaDB to MySQL.

mod words;

use sqlparser::ast::{
    BinaryLength, CharacterLength, ColumnOption, DataType, EnumMember, GeneratedAs, ObjectName,
    Statement,
};
use sqlparser::dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer};

use crate::Values;
use crate::sql::ValueType;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;
use words::{
    cockroach_words, mysql_words, sqlite_words, with_known_not_null, with_plain_comments,
    with_short_types, without_lists, without_placeholders,
};
pub use words::{is_word, keyword, parts};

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
            Self::Mysql | Self::Mariadb => mysql_words(&with_plain_comments(tokens)),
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

/// `GENERATED ALWAYS`, where only the database gives the value.
pub fn is_computed<'a>(mut options: impl Iterator<Item = &'a ColumnOption>) -> bool {
    options.any(|option| match option {
        ColumnOption::Generated { generated_as, .. } => *generated_as != GeneratedAs::ByDefault,
        _ => false,
    })
}
