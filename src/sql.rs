//! Read the rules of SQL types and columns.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use regex_syntax::hir::{Class, Hir, HirKind, Look, Repetition};
use sqlparser::ast::{
    AlterTableOperation, ArrayElemTypeDef, BinaryOperator, CharacterLength, CheckConstraint,
    ColumnOption, DataType, Expr, Ident, InTarget, ObjectName, Spanned as _, Statement,
    TableConstraint, UserDefinedTypeRepresentation, Value,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::keywords::Keyword;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan, Tokenizer};

use crate::Values;
use crate::amount::Amounts;
use crate::report::{Finding, Kind, Place, Unreadable};
use crate::rule::{Rule, Set};

/// An SQL type or a column.
#[derive(Debug)]
pub struct Item {
    pub place: Place,
    /// A type (`CREATE DOMAIN` or `CREATE TYPE ... AS ENUM`), not a column.
    pub is_type: bool,
    /// The type of the values. For a list, the type of its elements.
    data_type: ValueType,
    pub is_array: bool,
    /// A foreign key repeats a value of another column.
    pub is_reference: bool,
    pub checks: Vec<(Expr, Place)>,
}

#[derive(Debug)]
enum ValueType {
    /// A built-in type, or an enum with its values.
    Known(Values),
    /// Another type by name. Types of extensions are not in the files.
    Named(String),
    Other,
}

#[derive(Debug, Default)]
pub struct Schema {
    pub items: BTreeMap<String, Item>,
    /// Rules that no type can hold: over several columns, or about other kinds of values.
    pub left_out: Vec<(String, Place)>,
    pub findings: Vec<Finding>,
}

struct File<'a> {
    path: &'a Arc<Path>,
}

impl File<'_> {
    fn place(&self, span: Span) -> Place {
        place(self.path, span)
    }
}

fn place(path: &Arc<Path>, span: Span) -> Place {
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

impl Schema {
    /// Add the types and tables of one file. Other statements have no rules for values.
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let file = File { path };
        let dialect = PostgreSqlDialect {};
        let tokens = match Tokenizer::new(&dialect, text).tokenize_with_location() {
            Ok(tokens) => tokens,
            Err(err) => {
                let span = Span::new(err.location, err.location);
                return self.refuse(file.place(span), "this SQL file", &err.message);
            }
        };
        tokens
            .split(|token| token.token == Token::SemiColon)
            .for_each(|statement| self.read_statement(&file, statement));
    }

    fn refuse(&mut self, place: Place, what: &str, why: &str) {
        self.findings.push(Finding {
            kind: Kind::NotChecked,
            title: format!("cannot read {what}"),
            places: vec![(place, why.to_owned())],
            notes: Vec::new(),
        });
    }

    fn read_statement(&mut self, file: &File<'_>, tokens: &[TokenWithSpan]) {
        let words: Vec<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::Word(word) => Some((word.keyword, token.span)),
                _ => None,
            })
            .take(2)
            .collect();
        let [(verb, start), (object, _)] = words[..] else {
            return;
        };
        let is_relevant = match (verb, object) {
            (Keyword::CREATE, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => true,
            // Owners, defaults and storage settings say nothing about values.
            (Keyword::ALTER, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => {
                tokens.iter().any(|token| match &token.token {
                    Token::Word(word) => {
                        matches!(
                            word.keyword,
                            Keyword::ADD | Keyword::DROP | Keyword::RENAME | Keyword::TYPE
                        ) && token.span != start
                            && word.keyword != object
                    }
                    _ => false,
                })
            }
            _ => false,
        };
        if !is_relevant {
            return;
        }
        let parsed = Parser::new(&PostgreSqlDialect {})
            .with_tokens_with_locations(tokens.to_vec())
            .parse_statement();
        match parsed {
            Ok(Statement::CreateDomain(domain)) => {
                let checks = domain.constraints.iter().filter_map(|constraint| {
                    let TableConstraint::Check(check) = constraint else {
                        return None;
                    };
                    Some(checked(file, check))
                });
                let (data_type, is_array) = value_type(&domain.data_type);
                let item = Item {
                    place: file.place(domain.name.span()),
                    is_type: true,
                    data_type,
                    is_array,
                    is_reference: false,
                    checks: checks.collect(),
                };
                self.items.insert(key(&domain.name), item);
            }
            Ok(Statement::CreateType {
                name,
                representation,
            }) => {
                if let Some(UserDefinedTypeRepresentation::Enum { labels }) = representation {
                    let words = labels.into_iter().map(|label| label.value);
                    let item = Item {
                        place: file.place(name.span()),
                        is_type: true,
                        data_type: ValueType::Known(Values::Text(Rule::listed(words))),
                        is_array: false,
                        is_reference: false,
                        checks: Vec::new(),
                    };
                    self.items.insert(key(&name), item);
                }
            }
            Ok(Statement::CreateTable(table)) => {
                let name = key(&table.name);
                table.columns.iter().for_each(|column| {
                    let (data_type, is_array) = value_type(&column.data_type);
                    let options = column.options.iter().map(|option| &option.option);
                    let checks = options.clone().filter_map(|option| match option {
                        ColumnOption::Check(check) => Some(checked(file, check)),
                        _ => None,
                    });
                    let item = Item {
                        place: file.place(column.name.span),
                        is_type: false,
                        data_type,
                        is_array,
                        is_reference: options
                            .clone()
                            .any(|option| matches!(option, ColumnOption::ForeignKey(_))),
                        checks: checks.collect(),
                    };
                    self.items.insert(column_key(&name, &column.name), item);
                });
                let columns: Vec<_> = table.columns.iter().map(|c| c.name.clone()).collect();
                table
                    .constraints
                    .iter()
                    .for_each(|constraint| self.constrain(file, &name, &columns, constraint));
            }
            Ok(Statement::AlterTable(alter)) => {
                let name = key(&alter.name);
                let prefix = format!("{name}.");
                let columns: Vec<_> = self
                    .items
                    .keys()
                    .filter_map(|item| item.strip_prefix(&prefix))
                    .map(Ident::new)
                    .collect();
                alter
                    .operations
                    .iter()
                    .for_each(|operation| match operation {
                        AlterTableOperation::AddConstraint { constraint, .. } => {
                            self.constrain(file, &name, &columns, constraint);
                        }
                        AlterTableOperation::AddColumn { .. }
                        | AlterTableOperation::DropColumn { .. }
                        | AlterTableOperation::RenameColumn { .. }
                        | AlterTableOperation::DropConstraint { .. } => {
                            self.refuse(file.place(start), "a change of a table", NOT_CURRENT);
                        }
                        _ => {}
                    });
            }
            Ok(_) => self.refuse(file.place(start), "a change of a type", NOT_CURRENT),
            Err(err) => self.refuse(file.place(start), "this statement", &err.to_string()),
        }
    }

    /// Give the rule of a table to its column, if it is about only one.
    fn constrain(
        &mut self,
        file: &File<'_>,
        table: &str,
        columns: &[Ident],
        constraint: &TableConstraint,
    ) {
        match constraint {
            TableConstraint::ForeignKey(key) => key.columns.iter().for_each(|column| {
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.is_reference = true;
                }
            }),
            TableConstraint::Check(check) => {
                let text = check.expr.to_string();
                let words = Tokenizer::new(&PostgreSqlDialect {}, &text)
                    .tokenize()
                    .unwrap_or_default();
                let used: Vec<_> = columns
                    .iter()
                    .filter(|column| {
                        words.iter().any(|token| match token {
                            Token::Word(word) => word.value == column.value,
                            _ => false,
                        })
                    })
                    .collect();
                if let [column] = used[..] {
                    if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                        item.checks.push(checked(file, check));
                    }
                } else if used
                    .iter()
                    .any(|column| self.items.contains_key(&column_key(table, column)))
                {
                    let names: Vec<_> = used.iter().map(|column| column.value.as_str()).collect();
                    let what = format!("{table}: a rule over {}", names.join(", "));
                    self.left_out.push((what, checked(file, check).1));
                }
            }
            _ => {}
        }
    }

    /// The type with this name, which can leave out the schema.
    fn find_type(&self, name: &str) -> Option<&str> {
        let suffix = format!(".{name}");
        let is_match = |found: &&String| *found == name || found.ends_with(&suffix);
        self.items
            .iter()
            .filter(|(_, item)| item.is_type)
            .map(|(found, _)| found)
            .find(is_match)
            .map(String::as_str)
    }

    /// The type from the files that an item is based on.
    pub fn base(&self, item: &Item) -> Option<&str> {
        match &item.data_type {
            ValueType::Named(name) => self.find_type(name),
            _ => None,
        }
    }

    /// Whether the values can be compared: texts, whole numbers and bytes.
    pub fn is_known(&self, item: &Item) -> bool {
        self.known(item).is_some()
    }

    /// Without the rules of the types in between.
    fn known<'a>(&'a self, item: &'a Item) -> Option<&'a Values> {
        match &item.data_type {
            ValueType::Known(values) => Some(values),
            ValueType::Named(name) => {
                let base = self.items.get(self.find_type(name)?)?;
                self.known(base)
            }
            ValueType::Other => None,
        }
    }

    pub fn is_text(&self, item: &Item) -> bool {
        matches!(self.known(item), Some(Values::Text(_)))
    }

    /// The complete rule of a type, with the rules of the types it builds on.
    pub fn values(&self, item: &Item) -> Result<Values, Unreadable> {
        let refuse = |what: &str| Unreadable {
            what: what.to_owned(),
            place: item.place.clone(),
        };
        let base = match (&item.data_type, self.base(item)) {
            (ValueType::Known(values), _) => values.clone(),
            (_, Some(base)) => match self.items.get(base) {
                Some(base) => self.values(base)?,
                None => return Err(refuse("cannot find the type below this one")),
            },
            _ => {
                return Err(refuse(
                    "only texts, whole numbers and bytes can be compared",
                ));
            }
        };
        if item.is_array {
            return Err(refuse("this type holds a list, not one value"));
        }
        item.checks.iter().try_fold(base, |values, (check, place)| {
            let reader = Reader { path: &place.path };
            Ok(match values {
                Values::Text(rule) => Values::Text(rule.and(reader.read(check)?)),
                Values::Number(amounts) => {
                    Values::Number(amounts.and(&reader.amounts(check, &["value"])?))
                }
                Values::Bytes(amounts) => {
                    let length = ["octet_length(value)", "length(value)"];
                    Values::Bytes(amounts.and(&reader.amounts(check, &length)?))
                }
            })
        })
    }
}

const NOT_CURRENT: &str =
    "give the tables and types as they are now, for example from pg_dump --schema-only";

/// Names without quotes and in lower case, as PostgreSQL reads them.
fn key(name: &ObjectName) -> String {
    name.to_string().replace('"', "").to_lowercase()
}

fn column_key(table: &str, column: &Ident) -> String {
    format!("{table}.{}", column.value.to_lowercase())
}

fn checked(file: &File<'_>, check: &CheckConstraint) -> (Expr, Place) {
    ((*check.expr).clone(), file.place(check.expr.span()))
}

/// The type of the values, and whether there is a list of them.
fn value_type(data_type: &DataType) -> (ValueType, bool) {
    let number = |from: i64, to: i64| {
        let range = (i128::from(from), i128::from(to));
        ValueType::Known(Values::Number(Amounts::new([range])))
    };
    let value = match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => {
            return (value_type(element).0, true);
        }
        DataType::Text => ValueType::Known(Values::Text(Rule::any())),
        DataType::Varchar(length)
        | DataType::CharVarying(length)
        | DataType::CharacterVarying(length) => ValueType::Known(Values::Text(match length {
            Some(CharacterLength::IntegerLength { length, .. }) => {
                Rule::length(0, usize::try_from(*length).ok())
            }
            _ => Rule::any(),
        })),
        DataType::SmallInt(_) | DataType::Int2(_) => number(i16::MIN.into(), i16::MAX.into()),
        DataType::Int(_) | DataType::Integer(_) | DataType::Int4(_) => {
            number(i32::MIN.into(), i32::MAX.into())
        }
        DataType::BigInt(_) | DataType::Int8(_) => number(i64::MIN, i64::MAX),
        DataType::Bytea => ValueType::Known(Values::Bytes(Amounts::from(0))),
        DataType::Custom(name, _) => ValueType::Named(key(name)),
        _ => ValueType::Other,
    };
    (value, false)
}

/// Reads the rules of a type, where the value is called `VALUE`.
struct Reader<'a> {
    path: &'a Arc<Path>,
}

impl Reader<'_> {
    fn refuse<T>(&self, expr: &Expr, what: impl Into<String>) -> Result<T, Unreadable> {
        Err(Unreadable {
            what: what.into(),
            place: place(self.path, expr.span()),
        })
    }

    /// Compare the expression with a form. pg_dump adds casts to text, which change nothing.
    fn is(&self, expr: &Expr, form: &str) -> bool {
        let text = bare(expr).to_string().to_lowercase();
        let text = text.replace("::text", "").replace("(value)::", "value::");
        text.replace([' '], "").replace("((value))", "(value)") == form
    }

    fn is_length(&self, expr: &Expr) -> bool {
        self.is(expr, "char_length(value)") || self.is(expr, "length(value)")
    }

    fn text(&self, expr: &Expr) -> Result<String, Unreadable> {
        match bare(expr) {
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(text) => Ok(text.clone()),
                other => self.refuse(expr, format!("expected a text, found {other}")),
            },
            other => self.refuse(expr, format!("expected a text, found {other}")),
        }
    }

    fn array(&self, expr: &Expr) -> Result<Vec<String>, Unreadable> {
        match bare(expr) {
            Expr::Array(words) => words.elem.iter().map(|word| self.text(word)).collect(),
            _ => self.refuse(expr, "expected a list of texts"),
        }
    }

    fn number(&self, expr: &Expr) -> Result<usize, Unreadable> {
        expr.to_string()
            .parse()
            .or_else(|_not_a_number| self.refuse(expr, format!("expected a number, found {expr}")))
    }

    fn amount(&self, expr: &Expr) -> Result<i128, Unreadable> {
        // pg_dump writes a large or negative number as '-5'::integer.
        let plain = match expr {
            Expr::Nested(inner) => return self.amount(inner),
            Expr::Cast { expr: inner, .. } => return self.amount(inner),
            _ => expr.to_string().replace(['\'', ' '], ""),
        };
        plain.parse().or_else(|_not_a_number| {
            self.refuse(expr, format!("expected a whole number, found {expr}"))
        })
    }

    /// Read a rule about a number, or about a length in bytes.
    fn amounts(&self, expr: &Expr, subject: &[&str]) -> Result<Amounts, Unreadable> {
        use BinaryOperator as Op;
        let is_subject = |expr: &Expr| subject.iter().any(|form| self.is(expr, form));
        let any_of = |values: &[Expr]| {
            values.iter().try_fold(Amounts::new([]), |all, value| {
                Ok(all.or(&Amounts::one(self.amount(value)?)))
            })
        };
        match expr {
            Expr::Nested(inner) => self.amounts(inner, subject),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self
                .amounts(left, subject)?
                .and(&self.amounts(right, subject)?)),
            // A missing value is not a number. The rule is about the others.
            Expr::BinaryOp {
                left,
                op: Op::Or,
                right,
            } if self.is(left, "valueisnull") => self.amounts(right, subject),
            Expr::BinaryOp {
                left,
                op: Op::Or,
                right,
            } => Ok(self
                .amounts(left, subject)?
                .or(&self.amounts(right, subject)?)),
            Expr::BinaryOp { left, op, right } if is_subject(left) => {
                let limit = self.amount(right)?;
                match op {
                    Op::LtEq => Ok(Amounts::to(limit)),
                    Op::Lt => Ok(Amounts::to(limit.saturating_sub(1))),
                    Op::GtEq => Ok(Amounts::from(limit)),
                    Op::Gt => Ok(Amounts::from(limit.saturating_add(1))),
                    Op::Eq => Ok(Amounts::one(limit)),
                    Op::NotEq => Ok(Amounts::except(limit)),
                    _ => self.refuse(expr, "cannot read this rule"),
                }
            }
            Expr::Between {
                expr: inner,
                negated: false,
                low,
                high,
            } if is_subject(inner) => Ok(Amounts::new([(self.amount(low)?, self.amount(high)?)])),
            Expr::In {
                expr: inner,
                target: InTarget::List(values),
                negated: false,
                ..
            } if is_subject(inner) => any_of(values),
            // pg_dump writes IN like this.
            Expr::AnyOp {
                left,
                compare_op: Op::Eq,
                right,
                ..
            } if is_subject(left) => match bare(right) {
                Expr::Array(values) => any_of(&values.elem),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    fn read(&self, expr: &Expr) -> Result<Rule, Unreadable> {
        use BinaryOperator as Op;
        match expr {
            Expr::Nested(inner) => self.read(inner),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self.read(left)?.and(self.read(right)?)),
            // A missing value is not a text. The rule is about the others.
            Expr::BinaryOp {
                left,
                op: Op::Or,
                right,
            } if self.is(left, "valueisnull") => self.read(right),
            Expr::BinaryOp { left, op, right } if self.is_length(left) => {
                let limit = self.number(right)?;
                match op {
                    Op::LtEq => Ok(Rule::length(0, Some(limit))),
                    Op::Lt if limit > 0 => Ok(Rule::length(0, Some(limit - 1))),
                    Op::GtEq => Ok(Rule::length(limit, None)),
                    Op::Gt => Ok(Rule::length(limit + 1, None)),
                    Op::Eq => Ok(Rule::length(limit, Some(limit))),
                    _ => self.refuse(expr, "cannot read this rule"),
                }
            }
            Expr::Between {
                expr: subject,
                negated: false,
                low,
                high,
            } if self.is_length(subject) => {
                Ok(Rule::length(self.number(low)?, Some(self.number(high)?)))
            }
            Expr::In {
                expr: subject,
                target: InTarget::List(words),
                negated,
                ..
            } if self.is(subject, "value") => {
                let words: Vec<_> = words
                    .iter()
                    .map(|word| self.text(word))
                    .collect::<Result<_, _>>()?;
                Ok(if *negated {
                    Rule::except(words)
                } else {
                    Rule::listed(words)
                })
            }
            // pg_dump writes IN and NOT IN like this.
            Expr::AnyOp {
                left,
                compare_op: Op::Eq,
                right,
                ..
            } if self.is(left, "value") => Ok(Rule::listed(self.array(right)?)),
            Expr::AllOp {
                left,
                compare_op: Op::NotEq,
                right,
            } if self.is(left, "value") => Ok(Rule::except(self.array(right)?)),
            Expr::BinaryOp { left, op, right } if self.is(left, "value") => match op {
                Op::PGRegexMatch => self.pattern(right, true),
                Op::PGRegexNotMatch => self.pattern(right, false),
                Op::Eq if self.is(right, "btrim(value)") => Ok(Rule::trimmed(&space())),
                Op::Eq if self.is(right, "lower(value)") => self.refuse(
                    expr,
                    "lower() depends on the Unicode version of the database",
                ),
                Op::Eq => Ok(Rule::listed([self.text(right)?])),
                Op::NotEq => Ok(match self.text(right)? {
                    text if text.is_empty() => Rule::length(1, None),
                    text => Rule::except([text]),
                }),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            Expr::BinaryOp {
                left,
                op: Op::NotEq,
                right,
            } if self.is(left, "btrim(value)") && self.is(right, "''") => Ok(Rule::beyond(space())),
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// Read a pattern of one character or one run of characters.
    fn pattern(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let pattern = self.text(expr)?;
        // PostgreSQL counts these as control characters in every language setting.
        let plain = pattern.replace("[:cntrl:]", r"\u0001-\u001f\u007f-\u009f");
        self.check_syntax(expr, &plain)?;
        let parsed = regex_syntax::ParserBuilder::new()
            .dot_matches_new_line(true)
            .build()
            .parse(&plain);
        let hir = match parsed {
            Ok(hir) => hir,
            Err(err) => return self.refuse(expr, format!("cannot read this pattern: {err}")),
        };
        let parts = match hir.kind() {
            HirKind::Concat(parts) => parts.iter().collect(),
            _ => vec![&hir],
        };
        let is_look = |part: Option<&&Hir>, look: Look| {
            part.is_some_and(|part| matches!(part.kind(), HirKind::Look(found) if *found == look))
        };
        let from_start = is_look(parts.first(), Look::Start);
        let to_end = is_look(parts.last(), Look::End);
        let body: Vec<_> = parts
            .into_iter()
            .filter(|part| !matches!(part.kind(), HirKind::Look(Look::Start | Look::End)))
            .collect();
        let rule = match (matches, from_start, to_end, &body[..]) {
            // One such character anywhere.
            (true, false, false, [one]) => character(one).map(|set| Rule::beyond(set.not())),
            (false, false, false, [one]) => character(one).map(|set| Rule::every(set.not())),
            (false, true, false, [one]) => character(one).map(|set| Rule::first(set.not())),
            (false, false, true, [one]) => character(one).map(|set| Rule::last(set.not())),
            (true, true, true, [one]) => match run(one) {
                Some((set, min, max)) => Some(Rule::every(set).and(Rule::length(min, max))),
                None => character(one).map(|set| Rule::first(set).and(Rule::length(1, Some(1)))),
            },
            (true, true, true, [one, more]) => {
                character(one)
                    .zip(run(more))
                    .map(|(first, (rest, min, max))| {
                        Rule::first(first)
                            .and(Rule::rest(rest))
                            .and(Rule::length(min + 1, max.map(|max| max + 1)))
                    })
            }
            _ => None,
        };
        rule.map_or_else(
            || self.refuse(expr, "this pattern is more than a run of characters"),
            Ok,
        )
    }

    /// Refuse syntax that PostgreSQL and the pattern parser understand differently.
    fn check_syntax(&self, expr: &Expr, pattern: &str) -> Result<(), Unreadable> {
        let escapes = pattern
            .split('\\')
            .skip(1)
            .filter_map(|after| after.chars().next())
            .any(|c| c.is_ascii_alphanumeric() && !matches!(c, 'u' | 'U'));
        let differs = ["[:", "[.", "[=", "&&", "--", "~~", "(?"]
            .into_iter()
            .any(|syntax| pattern.contains(syntax));
        if escapes || differs {
            return self.refuse(
                expr,
                "this pattern can depend on the database or its language",
            );
        }
        Ok(())
    }
}

/// The expression without brackets and casts to text.
fn bare(expr: &Expr) -> &Expr {
    match expr {
        Expr::Nested(inner) => bare(inner),
        Expr::Cast {
            expr: inner,
            data_type,
            ..
        } if data_type.to_string().to_lowercase().starts_with("text") => bare(inner),
        _ => expr,
    }
}

fn space() -> Set {
    Set::new([(0x20, 0x20)])
}

fn character(hir: &Hir) -> Option<Set> {
    match hir.kind() {
        HirKind::Class(Class::Unicode(class)) => {
            Some(Set::new(class.iter().map(|range| {
                (u32::from(range.start()), u32::from(range.end()))
            })))
        }
        HirKind::Literal(literal) => {
            let text = std::str::from_utf8(&literal.0).ok()?;
            let mut chars = text.chars();
            let one = u32::from(chars.next()?);
            chars.next().is_none().then(|| Set::new([(one, one)]))
        }
        _ => None,
    }
}

fn run(hir: &Hir) -> Option<(Set, usize, Option<usize>)> {
    let HirKind::Repetition(Repetition { min, max, sub, .. }) = hir.kind() else {
        return None;
    };
    let max = max.map(usize::try_from).transpose().ok()?;
    Some((character(sub)?, usize::try_from(*min).ok()?, max))
}
