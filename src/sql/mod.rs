//! Read the rules of SQL types and columns.

pub mod database;
pub(crate) mod dropped;
pub mod migrations;
pub(crate) mod unique;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look, Repetition};
use sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ArrayElemTypeDef, BinaryOperator, CharacterLength,
    CheckConstraint, ColumnOption, DataType, Expr, Function, FunctionArg, FunctionArgExpr,
    FunctionArguments, Ident, InTarget, ObjectName, ReferentialAction, Spanned as _, Statement,
    TableConstraint, UnaryOperator, UserDefinedTypeRepresentation, Value, visit_expressions_mut,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Span, Token, TokenWithSpan, Tokenizer};

use crate::Values;
use crate::report::{Finding, Kind, Place, Unreadable};
use crate::sql::database::{Collation, Database, is_computed, mysql_pattern, table_collation};
use crate::sql::dropped::Dropped;
use crate::sql::unique::Uniques;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::class;
use crate::values::pattern::{Pattern, character};
use crate::values::rule::{Rule, Set};

/// An SQL type or a column.
#[derive(Debug)]
pub struct Item {
    pub place: Place,
    /// How the rules call the value: `value` in a type, or the name of the column.
    value: String,
    /// A type (`CREATE DOMAIN` or `CREATE TYPE ... AS ENUM`), not a column.
    pub is_type: bool,
    /// The type of the values. For a list, the type of its elements.
    data_type: ValueType,
    database: Database,
    pub collation: Collation,
    pub is_array: bool,
    /// A foreign key repeats a value of another column.
    pub is_reference: bool,
    pub checks: Vec<(Expr, Place)>,
    /// PostgreSQL does not compare it with the rules until a row uses it.
    pub default: Option<(Expr, Place)>,
    /// A migration that could not be followed can have changed it.
    pub doubt: Option<Unreadable>,
    /// Whether the column can be NULL, if that is known.
    pub takes_null: Option<bool>,
    /// The database can give a new row a value, such as the next number.
    pub is_filled: bool,
    /// Only the database gives the value.
    pub is_computed: bool,
}

impl Item {
    /// An enum.
    pub fn listed(place: Place, words: impl IntoIterator<Item = String>) -> Self {
        Self {
            place,
            value: "value".to_owned(),
            is_type: true,
            data_type: ValueType::Known(Values::Text(Rule::listed(words))),
            database: Database::Postgres,
            collation: Collation::default(),
            is_array: false,
            is_reference: false,
            checks: Vec::new(),
            default: None,
            doubt: None,
            takes_null: None,
            is_filled: false,
            is_computed: false,
        }
    }

    /// `enum('a', 'b')` in MySQL.
    pub fn is_list(&self) -> bool {
        matches!(&self.data_type, ValueType::Known(Values::Text(rule)) if rule.is_list())
    }

    pub fn has_rule(&self) -> bool {
        !self.checks.is_empty() || self.is_list()
    }

    /// An enum always stores its own spelling, so there everything counts.
    pub fn compare_with(&mut self, collation: Collation) {
        if !self.is_list() {
            self.collation = collation;
        }
    }

    /// A column, or a domain if there is no name. Each expression comes with its file.
    pub fn new(
        database: Database,
        place: Place,
        column: Option<&str>,
        data_type: &DataType,
        checks: Vec<(Expr, Arc<Path>)>,
        default: Option<(Expr, Arc<Path>)>,
    ) -> Self {
        let (data_type, is_array) = database.value_type(data_type);
        let located = |(expr, path): (Expr, Arc<Path>)| located(&File { path: &path }, &expr);
        Self {
            place,
            value: column.unwrap_or("value").to_owned(),
            is_type: column.is_none(),
            data_type,
            database,
            collation: Collation::default(),
            is_array,
            is_reference: false,
            checks: checks.into_iter().map(located).collect(),
            default: default.map(located),
            doubt: None,
            takes_null: None,
            is_filled: false,
            is_computed: false,
        }
    }
}

#[derive(Debug)]
pub enum ValueType {
    /// A built-in type, or an enum with its values.
    Known(Values),
    /// Another type by name. Types of extensions are not in the files.
    Named(String),
    /// A text that PostgreSQL compares in its own way, and why.
    OddText(&'static str),
    Other,
}

#[derive(Debug, Default)]
pub struct Schema {
    pub database: Database,
    pub items: BTreeMap<String, Item>,
    /// The tables, and whether all their columns are known.
    pub tables: BTreeMap<String, bool>,
    /// The conditions of partial indexes and rules over several columns, with their tables.
    pub conditions: Vec<(String, Expr, Arc<Path>)>,
    /// The tables come from migrations. Without them, they are what all migrations lead to.
    pub is_followed: bool,
    /// The last names of tables with a trigger, which can fill any column.
    pub triggered: BTreeSet<String>,
    pub uniques: Uniques,
    pub dropped: Dropped,
    /// The columns that `ON DELETE SET NULL` empties.
    pub emptied: Vec<String>,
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

impl Schema {
    /// Add the types and tables of one file. Other statements have no rules for values.
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let file = File { path };
        let tokens = match self.database.tokens(text) {
            Ok(tokens) => tokens,
            Err((at, why)) => {
                return self.refuse(file.place(Span::new(at, at)), "this SQL file", &why);
            }
        };
        self.triggered.extend(triggered(&tokens));
        tokens
            .split(|token| token.token == Token::SemiColon)
            .for_each(|statement| {
                self.uniques.read(self.database, statement);
                self.read_statement(&file, statement);
            });
    }

    fn refuse(&mut self, place: Place, what: &str, why: &str) {
        self.findings.push(Finding {
            kind: Kind::NotChecked,
            rule: None,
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
            .filter(|(word, _)| !MODIFIERS.contains(word))
            .take(2)
            .collect();
        let [(verb, start), (object, _)] = words[..] else {
            return;
        };
        let is_type_or_table = matches!(object, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE);
        if verb == Keyword::DROP && is_type_or_table {
            return self.drop_item(file, start, tokens);
        }
        let is_relevant = match (verb, object) {
            (Keyword::CREATE, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => true,
            // Owners, defaults and storage settings say nothing about values.
            (Keyword::ALTER, Keyword::TABLE | Keyword::DOMAIN | Keyword::TYPE) => {
                let next = |at: usize| {
                    let mut rest = tokens[at + 1..].iter();
                    rest.find(|token| !matches!(token.token, Token::Whitespace(_)))
                };
                // `pg_dump` writes `ALTER COLUMN id ADD GENERATED ALWAYS AS IDENTITY`.
                let is_identity = |at: usize| {
                    next(at).is_some_and(|token| {
                        token.token.to_string().eq_ignore_ascii_case("generated")
                    })
                };
                tokens
                    .iter()
                    .enumerate()
                    .any(|(at, token)| match &token.token {
                        Token::Word(word) => {
                            !is_identity(at)
                                && matches!(
                                    word.keyword,
                                    Keyword::ADD | Keyword::DROP | Keyword::RENAME | Keyword::TYPE
                                )
                                && token.span != start
                                && word.keyword != object
                        }
                        _ => false,
                    })
            }
            _ => false,
        };
        if !is_relevant {
            return self.read_other(tokens, file.path);
        }
        match self.database.parse(tokens) {
            Ok(Statement::CreateDomain(domain)) => {
                let checks = domain.constraints.iter().filter_map(|constraint| {
                    let TableConstraint::Check(check) = constraint else {
                        return None;
                    };
                    Some(((*check.expr).clone(), Arc::clone(file.path)))
                });
                let default = domain.default.clone();
                let item = Item::new(
                    self.database,
                    file.place(domain.name.span()),
                    None,
                    &domain.data_type,
                    checks.collect(),
                    default.map(|value| (value, Arc::clone(file.path))),
                );
                self.items.insert(key(&domain.name), item);
            }
            Ok(Statement::CreateType {
                name,
                representation,
            }) => {
                if let Some(UserDefinedTypeRepresentation::Enum { labels }) = representation {
                    let words = labels.into_iter().map(|label| label.value);
                    let item = Item::listed(file.place(name.span()), words);
                    self.items.insert(key(&name), item);
                }
            }
            Ok(Statement::CreateTable(table)) => {
                let name = key(&table.name);
                if table.query.is_some() {
                    let what = format!("{name}: columns that a query makes");
                    self.left_out.push((what, file.place(table.name.span())));
                }
                let has_all = table.query.is_none()
                    && table.like.is_none()
                    && table.inherits.is_none()
                    && table.partition_of.is_none();
                self.tables.insert(name.clone(), has_all);
                let collation = table_collation(&table.table_options.to_string());
                let is_about = |check: &CheckConstraint, column: &Ident| {
                    let mut words = values_in(&check.expr.to_string()).into_iter();
                    words.any(|word| word.eq_ignore_ascii_case(&column.value))
                };
                table.columns.iter().for_each(|column| {
                    let options = column.options.iter().map(|option| &option.option);
                    let own = |expr: &Expr| (expr.clone(), Arc::clone(file.path));
                    let checks = options.clone().filter_map(|option| match option {
                        ColumnOption::Check(check)
                            if check.enforced != Some(false) && is_about(check, &column.name) =>
                        {
                            Some(own(&check.expr))
                        }
                        _ => None,
                    });
                    let default = options.clone().find_map(|option| match option {
                        ColumnOption::Default(value) => Some(own(value)),
                        _ => None,
                    });
                    let column_name = column.name.value.to_lowercase();
                    let mut item = Item::new(
                        self.database,
                        file.place(column.name.span),
                        Some(&column_name),
                        &column.data_type,
                        checks.collect(),
                        default,
                    );
                    item.compare_with(
                        self.database
                            .collation(options.clone(), collation.as_deref()),
                    );
                    item.takes_null = Database::takes_null(&column.data_type, options.clone());
                    item.is_filled = self.database.fills(&column.data_type, options.clone());
                    item.is_computed = is_computed(options.clone());
                    item.is_reference = options
                        .clone()
                        .any(|option| matches!(option, ColumnOption::ForeignKey(_)));
                    self.items.insert(column_key(&name, &column.name), item);
                });
                let keys = table.columns.iter().flat_map(|column| {
                    let options = column.options.iter();
                    options.filter_map(move |option| match &option.option {
                        ColumnOption::ForeignKey(key) => Some((column, key)),
                        _ => None,
                    })
                });
                keys.filter(|(_, key)| key.on_delete == Some(ReferentialAction::SetNull))
                    .for_each(|(column, _)| self.emptied.push(column_key(&name, &column.name)));
                let columns: Vec<_> = table.columns.iter().map(|c| c.name.clone()).collect();
                // A rule after one column can be about another.
                let others = table.columns.iter().flat_map(|column| {
                    column
                        .options
                        .iter()
                        .filter_map(|option| match &option.option {
                            ColumnOption::Check(check) if !is_about(check, &column.name) => {
                                Some(TableConstraint::Check(check.clone()))
                            }
                            _ => None,
                        })
                });
                let rules = table.constraints.iter().cloned().chain(others);
                rules.for_each(|rule| self.constrain(file.path, &name, &columns, &rule));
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
                            self.constrain(file.path, &name, &columns, constraint);
                        }
                        AlterTableOperation::AlterColumn { column_name, op } => {
                            self.alter_null(&name, column_name, op);
                        }
                        AlterTableOperation::AddColumn { .. }
                        | AlterTableOperation::DropColumn { .. }
                        | AlterTableOperation::RenameColumn { .. }
                        | AlterTableOperation::ModifyColumn { .. }
                        | AlterTableOperation::ChangeColumn { .. }
                        | AlterTableOperation::DropConstraint { .. } => {
                            self.tables.insert(name.clone(), false);
                            self.refuse(file.place(start), "a change of a table", NOT_CURRENT);
                        }
                        _ => {}
                    });
            }
            Ok(_) => self.refuse(file.place(start), "a change of a type", NOT_CURRENT),
            Err(err) => self.refuse(file.place(start), "this statement", &err.to_string()),
        }
    }

    /// `ALTER TABLE users ALTER COLUMN name SET NOT NULL`, and the condition of an index.
    fn read_other(&mut self, tokens: &[TokenWithSpan], path: &Arc<Path>) {
        let words = tokens.iter().filter_map(|token| match &token.token {
            Token::Word(word) => Some(word.keyword),
            _ => None,
        });
        let words: Vec<_> = words.take(3).collect();
        let is_known = matches!(
            words[..],
            [Keyword::ALTER, Keyword::TABLE, ..]
                | [Keyword::CREATE, Keyword::INDEX, ..]
                | [Keyword::CREATE, Keyword::UNIQUE, Keyword::INDEX]
        );
        if !is_known {
            return;
        }
        let alter = match self.database.parse(tokens) {
            Ok(Statement::AlterTable(alter)) => alter,
            Ok(Statement::CreateIndex(index)) => {
                let table = key(&index.table_name);
                let condition = index.predicate.map(|expr| (table, expr, Arc::clone(path)));
                return self.conditions.extend(condition);
            }
            _ => return,
        };
        for operation in &alter.operations {
            if let AlterTableOperation::AlterColumn { column_name, op } = operation {
                self.alter_null(&key(&alter.name), column_name, op);
            }
        }
    }

    fn alter_null(&mut self, table: &str, column: &Ident, change: &AlterColumnOperation) {
        let takes_null = match change {
            AlterColumnOperation::SetNotNull => false,
            AlterColumnOperation::DropNotNull => true,
            // Such as `SET DEFAULT nextval('orders_id_seq')` in a dump.
            _ => {
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.is_filled = true;
                }
                return;
            }
        };
        if let Some(item) = self.items.get_mut(&column_key(table, column)) {
            item.takes_null = Some(takes_null);
        }
    }

    /// Give the rule of a table to its column, if it is about only one.
    pub fn constrain(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        columns: &[Ident],
        constraint: &TableConstraint,
    ) {
        let file = &File { path };
        match constraint {
            TableConstraint::ForeignKey(key) => key.columns.iter().for_each(|column| {
                if key.on_delete == Some(ReferentialAction::SetNull) {
                    self.emptied.push(column_key(table, column));
                }
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.is_reference = true;
                }
            }),
            TableConstraint::PrimaryKey(key) => key.columns.iter().for_each(|column| {
                let Expr::Identifier(column) = &column.column.expr else {
                    return;
                };
                if let Some(item) = self.items.get_mut(&column_key(table, column)) {
                    item.takes_null = Some(false);
                    item.is_filled = true;
                }
            }),
            TableConstraint::Check(check) if check.enforced != Some(false) => {
                let text = check.expr.to_string();
                let words = values_in(&text);
                let is_used = |column: &&Ident| {
                    let mut words = words.iter();
                    words.any(|word| word.eq_ignore_ascii_case(&column.value))
                };
                let used: Vec<_> = columns.iter().filter(is_used).collect();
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
                    let own = (table.to_owned(), (*check.expr).clone(), Arc::clone(path));
                    self.conditions.push(own);
                }
            }
            _ => {}
        }
    }

    /// `DROP` of something that was read before.
    fn drop_item(&mut self, file: &File<'_>, start: Span, tokens: &[TokenWithSpan]) {
        // A comment above it can name another table.
        let words = tokens.iter().map(|token| match &token.token {
            Token::Whitespace(_) => " ".to_owned(),
            token => token.to_string(),
        });
        let text = words.collect::<String>();
        let text = text.replace(['"', '`'], "").to_lowercase();
        let is_named = |name: &str| text.split([' ', ',', '\n', '\t']).any(|word| word == name);
        let is_dropped = |(name, item): (&String, &Item)| {
            let table = name.rsplit_once('.').map_or("", |(table, _)| table);
            is_named(if item.is_type { name } else { table })
        };
        if self.items.iter().any(is_dropped) {
            self.refuse(
                file.place(start),
                "a change of a type or table",
                NOT_CURRENT,
            );
        }
    }

    /// Whether the type of a column has a default of its own.
    pub fn has_default(&self, item: &Item) -> bool {
        let base = self.base(item).and_then(|name| self.items.get(name));
        base.is_some_and(|base| base.default.is_some())
    }

    /// A domain can refuse NULL for all its columns, and the linter does not read that.
    pub fn is_never_null(&self, item: &Item) -> bool {
        let base = self.base(item).and_then(|name| self.items.get(name));
        base.is_some_and(|base| !base.is_list())
    }

    /// The type with this name, which can leave out the schema if only one type has the name.
    fn find_type(&self, name: &str) -> Option<&str> {
        let types = || self.items.iter().filter(|(_, item)| item.is_type);
        if let Some((found, _)) = types().find(|(found, _)| *found == name) {
            return Some(found);
        }
        let suffix = format!(".{name}");
        let mut found = types().filter(|(found, _)| found.ends_with(&suffix));
        match (found.next(), found.next()) {
            (Some((only, _)), None) => Some(only),
            _ => None,
        }
    }

    /// The name of a type that is not in the files, or that several types have.
    pub fn unknown_type<'a>(&self, item: &'a Item) -> Option<&'a str> {
        match &item.data_type {
            ValueType::Named(name) if self.find_type(name).is_none() => Some(name),
            _ => None,
        }
    }

    /// A default that the rule of the item refuses.
    pub fn refused_default<'a>(&self, item: &'a Item) -> Option<&'a Place> {
        let (value, place) = item.default.as_ref()?;
        let ascii_only = RefCell::new(None);
        let reader = Reader {
            path: &place.path,
            value: &item.value,
            ascii_only: &ascii_only,
            line_end: &RefCell::new(None),
            takes_line: true,
            database: item.database,
            collation: item.collation,
        };
        // pg_dump casts a default to the type below the domain.
        let mut value = value;
        while let Expr::Cast { expr, .. } | Expr::Nested(expr) = value {
            value = expr;
        }
        let refused = match self.values(item).ok()? {
            Values::Text(rule) => !rule.accepts(&reader.text(value).ok()?),
            Values::Number(amounts) => !amounts.has(reader.amount(value).ok()?),
            Values::Bytes(_) => false,
        };
        refused.then_some(place)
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
        self.known(item).is_some() || self.odd_text(item).is_some()
    }

    fn odd_text(&self, item: &Item) -> Option<&'static str> {
        match &item.data_type {
            ValueType::OddText(why) => Some(why),
            ValueType::Named(name) => self.odd_text(self.items.get(self.find_type(name)?)?),
            _ => None,
        }
    }

    /// Without the rules of the types in between.
    fn known<'a>(&'a self, item: &'a Item) -> Option<&'a Values> {
        match &item.data_type {
            ValueType::Known(values) => Some(values),
            ValueType::Named(name) => {
                let base = self.items.get(self.find_type(name)?)?;
                self.known(base)
            }
            ValueType::OddText(_) | ValueType::Other => None,
        }
    }

    pub fn is_text(&self, item: &Item) -> bool {
        matches!(self.known(item), Some(Values::Text(_))) || self.odd_text(item).is_some()
    }

    /// The complete rule of a type, with the rules of the types it builds on.
    pub fn values(&self, item: &Item) -> Result<Values, Unreadable> {
        self.values_with(item, &RefCell::new(None), true)
    }

    /// The rule as if `$` in MySQL did not accept a line end after the text, and where it does.
    pub fn values_without_line_end(&self, item: &Item) -> Option<(Values, Unreadable)> {
        let line_end = RefCell::new(None);
        let values = self.values_with(item, &line_end, false).ok()?;
        Some((values, line_end.into_inner()?))
    }

    fn values_with(
        &self,
        item: &Item,
        line_end: &RefCell<Option<Unreadable>>,
        takes_line: bool,
    ) -> Result<Values, Unreadable> {
        let refuse = |what: &str| Unreadable {
            what: what.to_owned(),
            place: item.place.clone(),
        };
        if let Some(doubt) = &item.doubt {
            return Err(doubt.clone());
        }
        if let ValueType::OddText(why) = &item.data_type {
            return Err(refuse(why));
        }
        let base = match (&item.data_type, self.base(item)) {
            (ValueType::Known(values), _) => values.clone(),
            (_, Some(base)) => match self.items.get(base) {
                Some(base) => self.values_with(base, line_end, takes_line)?,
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
        let ascii_only = RefCell::new(None);
        let values = item
            .checks
            .iter()
            .try_fold(base, |values, (check, place)| {
                let reader = Reader {
                    path: &place.path,
                    value: &item.value,
                    ascii_only: &ascii_only,
                    line_end,
                    takes_line,
                    database: item.database,
                    collation: item.collation,
                };
                Ok(match values {
                    Values::Text(rule) => Values::Text(rule.and(&reader.read(check)?)),
                    Values::Number(amounts) => {
                        Values::Number(amounts.and(&reader.amounts(check, &["value"])?))
                    }
                    Values::Bytes(bytes) => Values::Bytes(bytes.and(&reader.bytes(check)?)),
                })
            })?;
        match (ascii_only.into_inner(), &values) {
            (Some(err), Values::Text(rule)) if !rule.is_ascii() => Err(err),
            _ => Ok(values),
        }
    }
}

const NOT_CURRENT: &str =
    "give the tables and types as they are now, for example from pg_dump --schema-only";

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

fn column_key(table: &str, column: &Ident) -> String {
    format!("{table}.{}", column.value.to_lowercase())
}

fn checked(file: &File<'_>, check: &CheckConstraint) -> (Expr, Place) {
    located(file, &check.expr)
}

/// The rule and its place. A rule can only use its own table, so `orders.status` is `status`.
fn located(file: &File<'_>, expr: &Expr) -> (Expr, Place) {
    let mut short = expr.clone();
    let _ = visit_expressions_mut(&mut short, |expr| {
        if let Expr::CompoundIdentifier(parts) = expr
            && let Some(last) = parts.pop()
        {
            *expr = Expr::Identifier(last);
        }
        ControlFlow::<()>::Continue(())
    });
    (short, file.place(expr.span()))
}

/// The type of the values, and whether there is a list of them.
pub fn postgres_type(data_type: &DataType) -> (ValueType, bool) {
    let number = |from: i64, to: i64| {
        let range = (i128::from(from), i128::from(to));
        ValueType::Known(Values::Number(Amounts::new([range])))
    };
    let value = match data_type {
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => {
            return (postgres_type(element).0, true);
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
        DataType::Bytea => ValueType::Known(Values::Bytes(Bytes::any())),
        DataType::Char(_) | DataType::Character(_) => {
            ValueType::OddText("char(n) ignores spaces at the end, use text or varchar")
        }
        DataType::Custom(name, _) => match key(name).as_str() {
            "bpchar" => ValueType::OddText("bpchar ignores spaces at the end, use text or varchar"),
            "citext" => ValueType::OddText("citext ignores capitals, Rust does not"),
            "name" => ValueType::OddText("PostgreSQL cuts a long name instead of refusing it"),
            name => ValueType::Named(name.to_owned()),
        },
        _ => ValueType::Other,
    };
    (value, false)
}

/// Reads the rules of a type or a column.
struct Reader<'a> {
    path: &'a Arc<Path>,
    value: &'a str,
    /// Why the rule can be read only if every character is ASCII.
    ascii_only: &'a RefCell<Option<Unreadable>>,
    /// Where `$` accepts a line end after the text.
    line_end: &'a RefCell<Option<Unreadable>>,
    takes_line: bool,
    database: Database,
    collation: Collation,
}

impl Reader<'_> {
    fn needs_ascii(&self, expr: &Expr, what: &str) {
        *self.ascii_only.borrow_mut() = Some(Unreadable {
            what: what.to_owned(),
            place: place(self.path, expr.span()),
        });
    }

    fn refuse<T>(&self, expr: &Expr, what: impl Into<String>) -> Result<T, Unreadable> {
        Err(Unreadable {
            what: what.into(),
            place: place(self.path, expr.span()),
        })
    }

    /// Compare the expression with a form that calls the value `value`. pg_dump adds casts to text, which change nothing.
    fn is(&self, expr: &Expr, form: &str) -> bool {
        let plain = |text: &str| {
            let text = text
                .to_lowercase()
                .replace([' ', '(', ')', '"', '`', '[', ']'], "");
            text.replace("::text", "").replace("::charactervarying", "")
        };
        plain(&bare(expr).to_string()) == plain(&form.replace("value", self.value))
    }

    /// What `trim` takes away.
    fn space(&self) -> Set {
        let all = (self.database == Database::Cockroach).then(|| class(r"\s"));
        all.flatten().unwrap_or_else(space)
    }

    fn is_length(&self, expr: &Expr) -> bool {
        if self.is(expr, "octet_length(value)") {
            self.needs_ascii(expr, "this counts bytes, not characters");
            return true;
        }
        if self.database.is_mysql() && self.is(expr, "length(value)") {
            self.needs_ascii(expr, "MySQL counts bytes here, not characters");
            return true;
        }
        self.is(expr, "char_length(value)")
            || self.is(expr, "character_length(value)")
            || self.is(expr, "length(value)")
    }

    /// Without the spaces at both ends.
    fn is_trimmed(&self, expr: &Expr) -> bool {
        self.is(expr, "btrim(value)") || self.is(expr, "trim(value)")
    }

    fn is_trimmed_length(&self, expr: &Expr) -> bool {
        let forms = ["length", "char_length", "octet_length"];
        let is = |form: &str, trim: &str| self.is(expr, &format!("{form}({trim}(value))"));
        forms
            .iter()
            .any(|form| is(form, "btrim") || is(form, "trim"))
    }

    /// Letters in a rule accept other capitals too, so it is not what it says.
    fn needs_capitals(&self, expr: &Expr, text: &str) -> Result<(), Unreadable> {
        if self.collation.ignores_capitals && text.chars().any(char::is_alphabetic) {
            return self.refuse(expr, "the database ignores capitals in this rule");
        }
        Ok(())
    }

    fn text(&self, expr: &Expr) -> Result<String, Unreadable> {
        match bare(expr) {
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(text) => Ok(text.clone()),
                Value::DoubleQuotedString(text) if self.database.is_mysql() => Ok(text.clone()),
                other => self.refuse(expr, format!("expected a text, found {other}")),
            },
            // SQLite takes "a" for a text if there is no such column.
            Expr::Identifier(word)
                if self.database == Database::Sqlite
                    && word.quote_style == Some('"')
                    && !word.value.eq_ignore_ascii_case(self.value) =>
            {
                Ok(word.value.clone())
            }
            other => self.refuse(expr, format!("expected a text, found {other}")),
        }
    }

    /// `typeof(value) = 'text'`, which holds for every value of the column.
    fn is_type_of(&self, expr: &Expr, names: &[&str]) -> bool {
        match expr {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } if self.database == Database::Sqlite && self.is(left, "typeof(value)") => self
                .text(right)
                .is_ok_and(|name| names.contains(&name.as_str())),
            _ => false,
        }
    }

    fn array(&self, expr: &Expr) -> Result<Vec<String>, Unreadable> {
        match bare(expr) {
            Expr::Array(words) => words.elem.iter().map(|word| self.text(word)).collect(),
            _ => {
                // `'{a,b}'::text[]`, as long as nothing in it has quotes.
                let list = self.text(expr)?;
                let inner = list
                    .strip_prefix('{')
                    .and_then(|list| list.strip_suffix('}'));
                let words: Option<Vec<_>> = inner.map(|inner| {
                    let words = inner.split(',').map(str::trim);
                    words.map(str::to_owned).collect()
                });
                let is_plain = |word: &String| {
                    let is_null = word.eq_ignore_ascii_case("null");
                    !word.is_empty() && !is_null && !word.contains(['"', '\\', '{', '}'])
                };
                words
                    .filter(|words| words.iter().all(is_plain))
                    .map_or_else(|| self.refuse(expr, "expected a list of texts"), Ok)
            }
        }
    }

    /// Every other text. Some collations also take `'a '` for `'a'`.
    fn except(&self, words: Vec<String>) -> Rule {
        if !self.collation.ignores_last_spaces {
            return Rule::except(words);
        }
        let patterns = words.iter().filter_map(|word| {
            let pattern = format!("^{} *$", regex_syntax::escape(word));
            Pattern::new(&regex_syntax::parse(&pattern).ok()?)
        });
        patterns.fold(Rule::except(words.clone()), |rule, pattern| {
            rule.and(&Rule::pattern(pattern, false))
        })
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

    /// The byte in `'\x02'`.
    fn byte(&self, expr: &Expr) -> Result<u8, Unreadable> {
        let plain = match expr {
            Expr::Nested(inner)
            | Expr::Cast {
                expr: inner,
                data_type: DataType::Bytea,
                ..
            } => return self.byte(inner),
            other => self.text(other)?,
        };
        match plain.strip_prefix("\\x").map(str::as_bytes) {
            Some([_, _]) => u8::from_str_radix(&plain[2..], 16).ok(),
            _ => None,
        }
        .map_or_else(
            || self.refuse(expr, "expected one byte, such as '\\x02'"),
            Ok,
        )
    }

    /// Read a rule about the length or the first byte.
    /// The rule without `value IS NULL OR`. It is about the values that are there.
    fn without_null<'e>(&self, expr: &'e Expr) -> &'e Expr {
        match expr {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Or,
                right,
            } if self.is(left, "valueisnull") => right,
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Or,
                right,
            } if self.is(right, "valueisnull") => left,
            _ => expr,
        }
    }

    fn bytes(&self, expr: &Expr) -> Result<Bytes, Unreadable> {
        let expr = self.without_null(expr);
        use BinaryOperator as Op;
        // The last two are the same function without the words of the standard.
        let is_first = |expr: &Expr| {
            [
                "substring(value from 1 for 1)",
                "substring(value, 1, 1)",
                "substr(value, 1, 1)",
            ]
            .iter()
            .any(|form| self.is(expr, form))
        };
        match expr {
            Expr::Nested(inner) => self.bytes(inner),
            _ if self.is_type_of(expr, &["blob"]) => Ok(Bytes::any()),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self.bytes(left)?.and(&self.bytes(right)?)),
            Expr::BinaryOp {
                left,
                op: Op::Or,
                right,
            } => Ok(self.bytes(left)?.or(&self.bytes(right)?)),
            Expr::BinaryOp {
                left,
                op: op @ (Op::Eq | Op::NotEq),
                right,
            } if is_first(left) => Ok(Bytes::starts_with(self.byte(right)?, *op == Op::Eq)),
            _ => {
                let length = ["octet_length(value)", "length(value)"];
                Ok(Bytes::length(&self.amounts(expr, &length)?))
            }
        }
    }

    /// Read a rule about a number, or about a length in bytes.
    fn amounts(&self, expr: &Expr, subject: &[&str]) -> Result<Amounts, Unreadable> {
        let expr = self.without_null(expr);
        use BinaryOperator as Op;
        let is_subject = |expr: &Expr| subject.iter().any(|form| self.is(expr, form));
        let any_of = |values: &[Expr]| {
            values.iter().try_fold(Amounts::new([]), |all, value| {
                Ok(all.or(&Amounts::one(self.amount(value)?)))
            })
        };
        match expr {
            Expr::Nested(inner) => self.amounts(inner, subject),
            _ if self.is_type_of(expr, &["integer"]) => Ok(Amounts::new([(i128::MIN, i128::MAX)])),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self
                .amounts(left, subject)?
                .and(&self.amounts(right, subject)?)),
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
            Expr::In {
                expr: inner,
                target: InTarget::List(values),
                negated: true,
                ..
            } if is_subject(inner) => Ok(any_of(values)?.not()),
            Expr::AllOp {
                left,
                compare_op: Op::NotEq,
                right,
            } if is_subject(left) => match bare(right) {
                Expr::Array(values) => Ok(any_of(&values.elem)?.not()),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            // A missing value is never compared.
            Expr::IsNotNull(inner) if self.is(inner, "value") => {
                Ok(Amounts::new([(i128::MIN, i128::MAX)]))
            }
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    fn read(&self, expr: &Expr) -> Result<Rule, Unreadable> {
        let expr = self.without_null(expr);
        use BinaryOperator as Op;
        match expr {
            Expr::Nested(inner) => self.read(inner),
            _ if self.is_type_of(expr, &["text"]) => Ok(Rule::any()),
            // Something else than spaces.
            Expr::BinaryOp { left, op, right } if self.is_trimmed_length(left) => {
                match (op, self.number(right)?) {
                    (Op::Gt | Op::NotEq, 0) | (Op::GtEq, 1) => Ok(Rule::beyond(self.space())),
                    _ => self.refuse(expr, "cannot read this rule"),
                }
            }
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self.read(left)?.and(&self.read(right)?)),
            Expr::BinaryOp {
                left,
                op: Op::Or,
                right,
            } => Ok(self.read(left)?.or(&self.read(right)?)),
            Expr::IsNotNull(inner) if self.is(inner, "value") => Ok(Rule::any()),
            Expr::Like {
                negated,
                any: false,
                expr: subject,
                pattern,
                escape_char: None,
            } if self.is(subject, "value") => self.like(pattern, !negated),
            Expr::RLike {
                negated,
                expr: subject,
                pattern,
                ..
            } if self.database.is_mysql() && self.is(subject, "value") => {
                self.regexp(pattern, !negated, false)
            }
            // MySQL writes `REGEXP` and `NOT REGEXP` like this.
            Expr::Function(call) => self.regexp_like(expr, call, true),
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr: inner,
            } => match bare(inner) {
                Expr::Function(call) => self.regexp_like(expr, call, false),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            // At least one character is the same in bytes.
            Expr::BinaryOp { left, op, right }
                if self.is(left, "length(value)")
                    && matches!(
                        (op, self.number(right)),
                        (Op::Gt, Ok(0)) | (Op::GtEq, Ok(1))
                    ) =>
            {
                Ok(Rule::length(1, None))
            }
            Expr::BinaryOp { left, op, right } if self.is_length(left) => {
                let limit = self.number(right)?;
                match op {
                    Op::LtEq => Ok(Rule::length(0, Some(limit))),
                    Op::Lt if limit > 0 => Ok(Rule::length(0, Some(limit - 1))),
                    Op::GtEq => Ok(Rule::length(limit, None)),
                    Op::Gt => Ok(Rule::length(limit + 1, None)),
                    Op::Eq => Ok(Rule::length(limit, Some(limit))),
                    Op::NotEq if limit == 0 => Ok(Rule::length(1, None)),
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
                    self.needs_capitals(expr, &words.concat())?;
                    self.except(words)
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
            } if self.is(left, "value") => Ok(self.except(self.array(right)?)),
            Expr::BinaryOp { left, op, right } if self.is(left, "value") => match op {
                Op::Glob => self.glob(right, true),
                Op::PGRegexNotMatch if self.database == Database::Sqlite => self.glob(right, false),
                Op::PGRegexMatch => self.pattern(right, true),
                Op::PGRegexNotMatch => self.pattern(right, false),
                Op::Eq if self.is_trimmed(right) => Ok(Rule::trimmed(&self.space())),
                // pg_dump writes LIKE like this.
                Op::PGLikeMatch => self.like(right, true),
                Op::PGNotLikeMatch => self.like(right, false),
                Op::Eq if self.is(right, "lower(value)") => {
                    self.needs_capitals(expr, "lower")?;
                    self.needs_ascii(
                        expr,
                        "lower() depends on the Unicode version of the database",
                    );
                    Ok(Rule::every(Set::of(|c| !c.is_ascii_uppercase())))
                }
                Op::Eq if self.is(right, "upper(value)") => {
                    self.needs_capitals(expr, "upper")?;
                    self.needs_ascii(
                        expr,
                        "upper() depends on the Unicode version of the database",
                    );
                    Ok(Rule::every(Set::of(|c| !c.is_ascii_lowercase())))
                }
                Op::Eq => Ok(Rule::listed([self.text(right)?])),
                Op::NotEq => Ok(match self.text(right)? {
                    text if text.is_empty() && self.collation.ignores_last_spaces => {
                        Rule::beyond(self.space())
                    }
                    text if text.is_empty() => Rule::length(1, None),
                    text => {
                        self.needs_capitals(expr, &text)?;
                        self.except(vec![text])
                    }
                }),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            Expr::BinaryOp {
                left,
                op: Op::NotEq,
                right,
            } if self.is_trimmed(left) && self.is(right, "''") => Ok(Rule::beyond(self.space())),
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// Read `LIKE`: `%` is any text and `_` is any character.
    fn like(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let text = self.text(expr)?;
        let is_sqlite = self.database == Database::Sqlite;
        if text.contains('\\') && !is_sqlite {
            return self.refuse(expr, "cannot read a LIKE pattern with an escape");
        }
        if !is_sqlite {
            self.needs_capitals(expr, &text)?;
        }
        let any = Hir::dot(regex_syntax::hir::Dot::AnyChar);
        let parts = text.chars().map(|c| match c {
            '%' => Hir::repetition(Repetition {
                min: 0,
                max: None,
                greedy: true,
                sub: Box::new(any.clone()),
            }),
            '_' => any.clone(),
            // SQLite ignores capitals here, but only those of ASCII.
            c if is_sqlite && c.is_ascii_alphabetic() => {
                let both = [c.to_ascii_uppercase(), c.to_ascii_lowercase()];
                let ranges = both.map(|c| ClassUnicodeRange::new(c, c));
                Hir::class(Class::Unicode(ClassUnicode::new(ranges)))
            }
            c => Hir::literal(c.to_string().into_bytes()),
        });
        let ends = [Look::Start, Look::End].map(Hir::look);
        let [start, end] = ends;
        let whole: Vec<_> = std::iter::once(start)
            .chain(parts)
            .chain(std::iter::once(end))
            .collect();
        match Pattern::new(&Hir::concat(whole)) {
            Some(pattern) => Ok(Rule::pattern(pattern, matches)),
            None => self.refuse(expr, "this pattern is too long"),
        }
    }

    /// Read a pattern. Those of one run of characters become a length and sets, which gives better
    /// messages.
    fn pattern(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let pattern = self.text(expr)?;
        // PostgreSQL counts these as control characters in every language setting.
        let control = match self.database {
            Database::Cockroach => r"\u0001-\u001f\u007f",
            _ => r"\u0001-\u001f\u007f-\u009f",
        };
        let plain = pattern.replace("[:cntrl:]", control);
        self.check_syntax(expr, &plain)?;
        self.matching(expr, &plain, matches)
    }

    /// `regexp_like(value, 'a')`, and `regexp_like(value, 'a', 'c')`, which does not ignore capitals.
    fn regexp_like(&self, expr: &Expr, call: &Function, matches: bool) -> Result<Rule, Unreadable> {
        let arguments = match &call.args {
            FunctionArguments::List(list) => &list.args[..],
            _ => &[],
        };
        let arguments: Vec<_> = arguments
            .iter()
            .filter_map(|argument| match argument {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
                _ => None,
            })
            .collect();
        let is_it = self.database == Database::Mysql && key(&call.name) == "regexp_like";
        match arguments[..] {
            [subject, pattern] if is_it && self.is(subject, "value") => {
                self.regexp(pattern, matches, false)
            }
            [subject, pattern, flags]
                if is_it && self.is(subject, "value") && self.text(flags)? == "c" =>
            {
                self.regexp(pattern, matches, true)
            }
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// Read `REGEXP` of MySQL.
    fn regexp(&self, expr: &Expr, matches: bool, has_capitals: bool) -> Result<Rule, Unreadable> {
        let pattern = self.text(expr)?;
        let is_maria = self.database == Database::Mariadb;
        if pattern.is_empty() && !is_maria {
            return self.refuse(expr, "MySQL gives an error for an empty pattern");
        }
        if !has_capitals {
            self.needs_capitals(expr, &pattern)?;
        }
        let Some((plain, has_end)) = mysql_pattern(&pattern, self.takes_line, is_maria) else {
            return self.refuse(expr, "cannot read this pattern");
        };
        if has_end && matches {
            *self.line_end.borrow_mut() = Some(Unreadable {
                what: r"in MySQL, `$` also accepts a line end after the text, and `\z` does not"
                    .to_owned(),
                place: place(self.path, expr.span()),
            });
        }
        self.matching(expr, &plain, matches)
    }

    /// Read `GLOB`: `*` is any text, `?` is any character, and `[a-z]` is one of these.
    fn glob(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let text = self.text(expr)?;
        let inner = text.trim_start_matches('*');
        let start = if inner.len() == text.len() { "^" } else { "" };
        let body = inner.trim_end_matches('*');
        let end = if body.len() == inner.len() { "$" } else { "" };
        if body.is_empty() && inner.len() < text.len() {
            return self.refuse(expr, "this pattern accepts every text");
        }
        let mut pattern = start.to_owned();
        let mut chars = body.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '*' => pattern.push_str(".*"),
                '?' => pattern.push('.'),
                '[' => {
                    pattern.push('[');
                    if chars.next_if_eq(&'^').is_some() {
                        pattern.push('^');
                    }
                    // A bracket at the start is one of the characters.
                    let mut is_first = true;
                    loop {
                        match chars.next() {
                            Some(']') if !is_first => break,
                            Some('-') if !is_first && chars.peek() != Some(&']') => {
                                pattern.push('-');
                            }
                            Some(c) => pattern.push_str(&format!("\\x{{{:x}}}", u32::from(c))),
                            None => return self.refuse(expr, "this pattern has no end"),
                        }
                        is_first = false;
                    }
                    pattern.push(']');
                }
                c => pattern.push_str(&regex_syntax::escape(&c.to_string())),
            }
        }
        pattern.push_str(end);
        self.matching(expr, &pattern, matches)
    }

    fn matching(&self, expr: &Expr, plain: &str, matches: bool) -> Result<Rule, Unreadable> {
        let parsed = regex_syntax::ParserBuilder::new()
            .dot_matches_new_line(self.database != Database::Cockroach)
            .build()
            .parse(plain);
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
                Some((set, min, max)) => Some(Rule::every(set).and(&Rule::length(min, max))),
                None => character(one).map(|set| Rule::first(set).and(&Rule::length(1, Some(1)))),
            },
            (true, true, true, [one, more]) => {
                character(one)
                    .zip(run(more))
                    .map(|(first, (rest, min, max))| {
                        Rule::first(first)
                            .and(&Rule::rest(rest))
                            .and(&Rule::length(min + 1, max.map(|max| max + 1)))
                    })
            }
            _ => None,
        };
        let whole = || Some(Rule::pattern(Pattern::new(&hir)?, matches));
        rule.or_else(whole).map_or_else(
            || {
                self.refuse(
                    expr,
                    "this pattern is too long, or has `^` or `$` in its middle",
                )
            },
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

/// The expression without brackets, casts to text and the character set of a text.
fn bare(expr: &Expr) -> &Expr {
    match expr {
        Expr::Nested(inner) | Expr::Prefixed { value: inner, .. } => bare(inner),
        Expr::Cast {
            expr: inner,
            data_type,
            ..
        } if is_text_cast(data_type) => bare(inner),
        _ => expr,
    }
}

fn space() -> Set {
    Set::new([(0x20, 0x20)])
}

/// A cast that changes nothing. One with a length could cut the text.
fn is_text_cast(data_type: &DataType) -> bool {
    let name = data_type.to_string().to_lowercase();
    [
        "text",
        "text[]",
        "character varying",
        "character varying[]",
        "varchar",
        "varchar[]",
    ]
    .contains(&name.as_str())
}

fn run(hir: &Hir) -> Option<(Set, usize, Option<usize>)> {
    let HirKind::Repetition(Repetition { min, max, sub, .. }) = hir.kind() else {
        return None;
    };
    let max = max.map(usize::try_from).transpose().ok()?;
    Some((character(sub)?, usize::try_from(*min).ok()?, max))
}
