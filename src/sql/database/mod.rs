//! What the databases read in different ways. CockroachDB is close to PostgreSQL, and MariaDB to MySQL.

mod pattern;
mod types;
mod words;

use sqlparser::ast::{ColumnOption, DataType, GeneratedAs, ObjectName, Statement};
use sqlparser::dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer};

use crate::Values;
use crate::sql::ValueType;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;
pub use pattern::mysql_pattern;
use types::{mysql_type, numbers, postgres_type, serial, sqlite_type, texts};
use words::{
    cockroach_words, mysql_words, sqlite_words, with_commas, with_domain_as, with_known_not_null,
    with_plain_comments, with_short_types, without_commands, without_lines, without_lists,
    without_placeholders,
};
pub use words::{is_word, keyword, parts};

/// Whether a name is the one in the SQL. PostgreSQL cuts both after 63 bytes, and people write what is
/// left or the whole name.
pub fn is_same_name(name: &str, sql: &str) -> bool {
    let cut = |name: &str| name[..name.floor_char_boundary(63)].to_owned();
    name == sql || (name.len().max(sql.len()) > 63 && cut(name) == cut(sql))
}

pub(crate) const ONLY_ACCENTS: &str =
    "only letters such as `é` differ, and the database can ignore that";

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
    /// Whether that is only so for the letters of ASCII.
    pub only_ascii: bool,
    pub ignores_last_spaces: bool,
}

impl Collation {
    /// The same text for all those that `=` takes for equal.
    fn fold(self, text: &str) -> String {
        let text = match self.ignores_last_spaces {
            true => text.trim_end_matches(' '),
            false => text,
        };
        match (self.ignores_capitals, self.only_ascii) {
            (false, _) => text.to_owned(),
            (true, false) => text.to_lowercase(),
            (true, true) => text.to_ascii_lowercase(),
        }
    }

    /// Whether it can ignore accents too. How far it does depends on the version.
    /// shortcut: one with `_as_ci` only takes some signs for letters, such as `…` for `...`. Look at the
    /// name of the collation if somebody misses a line about an accent there.
    pub(crate) fn is_loose(self) -> bool {
        self.ignores_capitals && !self.only_ascii
    }

    /// Whether a column with this rule takes the text, for example as its default. If that is not
    /// clear, it does.
    pub(crate) fn takes(self, rule: &Rule, text: &str) -> bool {
        rule.takes(text, &|text| self.fold(text), self.is_loose())
    }

    /// Whether only accents decide if a column with this rule takes the text.
    pub(crate) fn is_unclear(self, rule: &Rule, text: &str) -> bool {
        let fold = |text: &str| self.fold(text);
        self.is_loose() && rule.takes(text, &fold, true) != rule.takes(text, &fold, false)
    }

    /// Whether a query for the text can find something in a column with this rule. If that is not
    /// clear, it can.
    pub(crate) fn finds(self, rule: &Rule, text: &str) -> bool {
        rule.takes_a_spelling(text, &|text| self.fold(text), self.is_loose())
    }

    /// The values of a column, with its words in the spellings of the code. The second answer also
    /// counts words that the database only may take for the same.
    pub(crate) fn spelled_like(self, code: &Values, column: Values) -> (Values, Values) {
        let fold = |text: &str| self.fold(text);
        match (column, code) {
            (Values::Text(rule), Values::Text(code)) if self.ignores_capitals => {
                let exact = rule.spelled_like(code, &fold, false);
                let loose = match self.is_loose() {
                    true => rule.spelled_like(code, &fold, true),
                    false => exact.clone(),
                };
                (Values::Text(exact), Values::Text(loose))
            }
            (column, _) => (column.clone(), column),
        }
    }
}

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
        let read = |text: &str| Tokenizer::new(self.dialect(), text).tokenize_with_location();
        let tokens = if self.is_postgres() {
            // The rest of a line for `psql` can be text that is no SQL at all.
            let tokens = read(&text).or_else(|err| read(&without_lines(&text)).map_err(|_| err));
            tokens.map(without_commands)
        } else {
            read(&text)
        };
        tokens.map_err(|err| (err.location, err.message))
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
            Self::Postgres => with_known_not_null(&without_lists(&with_domain_as(tokens))),
            Self::Cockroach => cockroach_words(&tokens),
            Self::Mysql | Self::Mariadb => mysql_words(&with_plain_comments(tokens)),
            Self::Sqlite => sqlite_words(&with_short_types(&with_commas(tokens))),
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
                    // `_ai_cs` of MariaDB ignores accents, so it is not exact either.
                    let is_exact = name.ends_with("_cs") && !name.ends_with("_ai_cs");
                    name == "binary" || name.ends_with("_bin") || is_exact
                }),
                only_ascii: false,
                // shortcut: without a name it is the one of MySQL 8. Ask for it if somebody has an
                // older server and does not name it.
                ignores_last_spaces: name.map_or(self == Self::Mariadb, |name| {
                    name != "binary" && !name.contains("_0900_") && !name.contains("nopad")
                }),
            },
            Self::Sqlite => Collation {
                ignores_capitals: name == Some("nocase"),
                only_ascii: true,
                ignores_last_spaces: name == Some("rtrim"),
            },
        }
    }

    /// The type of the values, and whether there is a list of them.
    pub fn value_type(self, data_type: &DataType) -> (ValueType, bool) {
        match self {
            Self::Postgres => postgres_type(data_type),
            Self::Cockroach => match data_type {
                DataType::Int(_) | DataType::Integer(_) => {
                    (numbers(i64::MIN.into(), i64::MAX.into()), false)
                }
                DataType::String(length) => {
                    let length = length.and_then(|length| usize::try_from(length).ok());
                    (texts(Rule::length(0, length)), false)
                }
                // It has 64 bits, whatever the name says.
                DataType::Custom(name, _) if serial(name).is_some() => {
                    (numbers(i64::MIN.into(), i64::MAX.into()), false)
                }
                DataType::Bytes(_) => (ValueType::Known(Values::Bytes(Bytes::any())), false),
                _ => postgres_type(data_type),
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

/// `GENERATED ALWAYS`, where only the database gives the value.
pub fn is_computed<'a>(mut options: impl Iterator<Item = &'a ColumnOption>) -> bool {
    options.any(|option| match option {
        ColumnOption::Generated { generated_as, .. } => *generated_as != GeneratedAs::ByDefault,
        _ => false,
    })
}
