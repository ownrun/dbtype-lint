//! Follow migrations, in their order, to the tables and types that they leave.
//!
//! A change that cannot be followed puts what it touches in doubt. That is `not checked` later, and
//! everything else is compared as usual.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterColumnOperation, AlterIndexOperation, AlterTableOperation, AlterTypeOperation,
    ArrayElemTypeDef, ColumnDef, ColumnOption, CreateTable, CreateTableLikeKind, DataType, Expr,
    Ident, ObjectName, ObjectType, RenameTableNameKind, Spanned as _, Statement, TableConstraint,
    UserDefinedTypeRepresentation, Value, visit_expressions, visit_expressions_mut,
};
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Location, Span, Token, TokenWithSpan};

use crate::report::{Place, Unreadable};
use crate::sql::database::{
    Collation, Database, is_computed, is_word, keyword, parts, table_collation,
};
use crate::sql::dropped::Dropped;
use crate::sql::unique::Uniques;
use crate::sql::{self, MODIFIERS, Schema, key, place, values_in};

#[derive(Debug, Clone)]
struct Column {
    name: String,
    place: Place,
    data_type: DataType,
    default: Option<(Expr, Arc<Path>)>,
    collation: Collation,
    doubt: Option<Unreadable>,
    /// Nothing if a script changes it only in some cases.
    takes_null: Option<bool>,
    is_filled: bool,
    is_computed: bool,
    /// A part of the primary key, which is never NULL.
    is_key: bool,
}

impl Column {
    fn is_same(&self, other: &Self) -> bool {
        let default = |column: &Self| column.default.as_ref().map(|(value, _)| value.clone());
        self.data_type == other.data_type
            && default(self) == default(other)
            && self.collation == other.collation
            && self.doubt.is_some() == other.doubt.is_some()
    }
}

/// The rule after a column has no name in MariaDB. It goes away with the next change of the column.
fn column_rule(column: &str) -> String {
    format!("rule of {column}")
}

#[derive(Debug, Clone)]
struct Constraint {
    name: String,
    rule: TableConstraint,
    path: Arc<Path>,
}

impl Constraint {
    fn mentions(&self, column: &str) -> bool {
        match &self.rule {
            TableConstraint::Check(check) => is_in(&check.expr, column),
            TableConstraint::ForeignKey(key) => {
                key.columns.iter().any(|found| lower(found) == column)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
struct Table {
    place: Place,
    columns: Vec<Column>,
    constraints: Vec<Constraint>,
    collation: Option<String>,
    /// Some columns come from a query or from another table.
    has_others: bool,
    /// A change of the table could not be followed.
    is_unsure: bool,
    /// The conditions of its partial indexes, by the names of the indexes.
    indexes: Vec<(String, Expr, Arc<Path>)>,
}

impl Table {
    fn column(&mut self, name: &Ident) -> Result<&mut Column, Failure> {
        let name = lower(name);
        let found = self.columns.iter_mut().find(|column| column.name == name);
        found.ok_or_else(|| Failure::from("no earlier migration creates the column"))
    }

    /// The rules use the new name then.
    fn rename_column(&mut self, path: &Arc<Path>, old: &Ident, new: &Ident) -> Result<(), Failure> {
        let column = self.column(old)?;
        column.name = lower(new);
        column.place = place(path, new.span);
        let (from, to) = (column_rule(&lower(old)), column_rule(&lower(new)));
        let own = self.constraints.iter_mut().filter(|rule| rule.name == from);
        own.for_each(|rule| rule.name.clone_from(&to));
        let rename = |ident: &mut Ident| {
            if lower(ident) == lower(old) {
                ident.value.clone_from(&new.value);
            }
        };
        let rename_in = |expr: &mut Expr| {
            let _ = visit_expressions_mut(expr, |expr| {
                match expr {
                    Expr::Identifier(ident) => rename(ident),
                    Expr::CompoundIdentifier(parts) => {
                        parts.last_mut().into_iter().for_each(rename);
                    }
                    _ => {}
                }
                ControlFlow::<()>::Continue(())
            });
        };
        let indexes = self.indexes.iter_mut();
        indexes.for_each(|(_, condition, _)| rename_in(condition));
        let rules = self.constraints.iter_mut();
        rules.for_each(|rule| match &mut rule.rule {
            TableConstraint::Check(check) => rename_in(&mut check.expr),
            TableConstraint::ForeignKey(key) => key.columns.iter_mut().for_each(rename),
            _ => {}
        });
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct Type {
    place: Place,
    body: Body,
    /// Only domains have them.
    constraints: Vec<Constraint>,
    doubt: Option<Unreadable>,
}

#[derive(Debug, Clone, PartialEq)]
enum Body {
    Enum(Vec<String>),
    Domain(Box<DataType>, Option<Box<Expr>>),
}

/// Why a statement has no result.
enum Failure {
    /// What it creates is there already.
    Exists,
    Unclear(String),
}

impl From<&str> for Failure {
    fn from(why: &str) -> Self {
        Self::Unclear(why.to_owned())
    }
}

fn default_of<'a>(
    path: &Arc<Path>,
    mut options: impl Iterator<Item = &'a ColumnOption>,
) -> Option<(Expr, Arc<Path>)> {
    options.find_map(|option| match option {
        ColumnOption::Default(value) => Some((value.clone(), Arc::clone(path))),
        _ => None,
    })
}

const NOT_CREATED: &str = "no earlier migration creates it";

#[derive(Debug, Clone, Default)]
pub struct Migrations {
    database: Database,
    tables: BTreeMap<String, Table>,
    types: BTreeMap<String, Type>,
    /// Tables that are gone after the migration, or that could not be read.
    ignored: BTreeSet<String>,
    left_out: Vec<(String, Place)>,
    triggered: BTreeSet<String>,
    uniques: Uniques,
    dropped: Dropped,
}

/// Whether the file takes a migration back.
pub fn is_down(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name == "down.sql" || name.ends_with(".down.sql")
}

/// Sorts `V2__b.sql` before `V10__a.sql`. Prisma and Diesel sort their folders as texts, and Diesel
/// leaves out the dashes: `20250625_b` is after `20250409154352_a`.
pub fn order(path: &Path) -> Vec<(u128, String)> {
    let folder = path.parent().and_then(Path::file_name);
    let folder = folder.unwrap_or_default().to_string_lossy();
    let version = match path.file_name().and_then(|name| name.to_str()) {
        Some("migration.sql") => Some(folder.into_owned()),
        Some("up.sql") => folder.split('_').next().map(|own| own.replace('-', "")),
        _ => None,
    };
    let above = path.parent().and_then(Path::parent);
    let (path, version) = match (above, version) {
        (Some(above), Some(version)) => (above.join(""), Some(version)),
        _ => (path.to_owned(), None),
    };
    let text = path.to_string_lossy();
    let mut parts = vec![(0_u128, String::new())];
    let mut was_digit = false;
    for c in text.chars() {
        if c.is_ascii_digit() != was_digit && c.is_ascii_digit() {
            parts.push((0, String::new()));
        }
        was_digit = c.is_ascii_digit();
        if let Some((number, rest)) = parts.last_mut() {
            match c.to_digit(10) {
                Some(digit) => *number = number.saturating_mul(10).saturating_add(digit.into()),
                None => rest.push(c),
            }
        }
    }
    parts.extend(version.map(|version| (0, version)));
    parts
}

pub(crate) fn lower(name: &Ident) -> String {
    name.value.to_lowercase()
}

pub(crate) fn last(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The name with the schema of the other one.
pub(crate) fn beside(other: &str, name: &str) -> String {
    match other.rsplit_once('.') {
        Some((schema, _)) => format!("{schema}.{name}"),
        None => name.to_owned(),
    }
}

/// `public` is where a name without a schema goes.
pub(crate) fn known(name: &ObjectName) -> String {
    let name = key(name);
    name.strip_prefix("public.").unwrap_or(&name).to_owned()
}

fn object(name: &str) -> ObjectName {
    ObjectName::from(name.split('.').map(Ident::new).collect::<Vec<_>>())
}

/// The key of a name, which can leave out the schema if only one has the name.
pub(crate) fn find<T>(all: &BTreeMap<String, T>, name: &str) -> Option<String> {
    if all.contains_key(name) {
        return Some(name.to_owned());
    }
    let mut found = all.keys().filter(|key| last(key) == name);
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

fn is_in(expr: &Expr, column: &str) -> bool {
    let words = values_in(&expr.to_string());
    words.iter().any(|word| word.eq_ignore_ascii_case(column))
}

/// The name of the type, also below a list.
fn type_name(data_type: &mut DataType) -> Option<&mut ObjectName> {
    match data_type {
        DataType::Custom(name, _) => Some(name),
        DataType::Array(ArrayElemTypeDef::SquareBracket(element, _)) => type_name(element),
        _ => None,
    }
}

fn plain_type(data_type: &DataType) -> DataType {
    let mut data_type = data_type.clone();
    if let Some(name) = type_name(&mut data_type) {
        let plain = known(name);
        *name = object(&plain);
        match plain.as_str() {
            "smallserial" | "serial2" => return DataType::SmallInt(None),
            "serial" | "serial4" => return DataType::Integer(None),
            "bigserial" | "serial8" => return DataType::BigInt(None),
            _ => {}
        }
    }
    data_type
}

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
fn start(tokens: &[TokenWithSpan]) -> Option<usize> {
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
fn head_length(tokens: &[TokenWithSpan]) -> usize {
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
fn can_change(operation: &[TokenWithSpan]) -> bool {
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
        _ => words.iter().any(|word| CHANGES.contains(word)),
    }
}

/// The names in `IF NOT EXISTS (SELECT ... FROM pg_type WHERE typname = 'mood')`.
fn names_if_missing(condition: &[TokenWithSpan]) -> Vec<&str> {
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
fn dynamic_change(texts: &str) -> Option<Keyword> {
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
fn is_about_keys(texts: &[&str]) -> bool {
    let looks_up = |names: [&str; 2]| texts.iter().any(|text| names.contains(text));
    let all = texts.join(" ").to_uppercase();
    let mut words = all.split(|c: char| !c.is_alphanumeric() && c != '_');
    looks_up(["f", "FOREIGN KEY"])
        && !looks_up(["c", "CHECK"])
        && !words
            .any(|word| ["CHECK", "COLUMN", "RENAME", "TYPE", "DOMAIN", "DEFAULT"].contains(&word))
        && !all.contains("DROP TABLE")
}

/// Tools that keep both directions in one file start the second one with such a line.
fn up_part(text: &str) -> &str {
    let is_down = |line: &str| {
        let line = line.trim().to_lowercase();
        line.starts_with("-- migrate:down") || line.starts_with("-- +goose down")
    };
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        if is_down(line) {
            return &text[..end];
        }
        end += line.len();
    }
    text
}

impl Migrations {
    pub fn new(database: Database) -> Self {
        Self {
            database,
            ..Self::default()
        }
    }

    /// Apply one file.
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let text = up_part(text);
        let tokens = match self.database.tokens(text) {
            Ok(tokens) => tokens,
            Err((at, why)) => {
                let place = place(path, Span::new(at, at));
                self.doubt_words(text, &why, &place);
                self.left_out
                    .push((format!("a migration that cannot be read: {why}"), place));
                return;
            }
        };
        self.triggered.extend(sql::triggered(&tokens));
        let tokens = if self.database.is_mysql() {
            self.without_procedures(path, tokens)
        } else {
            tokens
        };
        tokens
            .split(|token| token.token == Token::SemiColon)
            .for_each(|statement| {
                self.uniques.read(self.database, statement);
                self.dropped.read(self.database, path, statement);
                self.read_statement(path, statement);
            });
    }

    /// MySQL has no conditions outside of procedures, so many migrations make one, call it and drop
    /// it. The statements in its body do not run on their own.
    fn without_procedures(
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

    fn read_statement(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        let words: Vec<_> = tokens.iter().filter_map(keyword).take(5).collect();
        let Some(first) = tokens.iter().find(|token| keyword(token).is_some()) else {
            return;
        };
        let here = place(path, first.span);
        let bodies = tokens.iter().filter_map(|token| match &token.token {
            Token::DollarQuotedString(body) => {
                let tag = body.tag.as_ref().map_or(0, String::len) + 2;
                Some((body.value.as_str(), token.span.start, tag))
            }
            Token::SingleQuotedString(body) => Some((body.as_str(), token.span.start, 1)),
            _ => None,
        });
        match words[..] {
            [Keyword::DO, ..] => bodies.for_each(|(body, start, skipped)| {
                self.read_script(path, body, start, skipped, &here);
            }),
            // `SET @change = 'ALTER TABLE ...'; PREPARE statement FROM @change;`
            [
                Keyword::SET | Keyword::PREPARE | Keyword::SELECT | Keyword::WITH,
                ..,
            ] if self.database.is_mysql() => self.read_prepared(path, tokens, &here),
            // `SELECT add_time_columns('orders')`
            [Keyword::SELECT | Keyword::CALL, ..] => bodies.for_each(|(body, ..)| {
                let name = body.replace('"', "").to_lowercase();
                let tables = self.tables.iter_mut();
                tables
                    .filter(|(own, _)| **own == name || last(own) == name)
                    .for_each(|(_, table)| table.is_unsure = true);
            }),
            [Keyword::DROP, Keyword::SCHEMA, ..] => self.drop_schemas(tokens),
            [Keyword::CREATE, ..]
                if words.contains(&Keyword::FUNCTION) || words.contains(&Keyword::PROCEDURE) =>
            {
                let texts: Vec<_> = bodies.map(|(body, ..)| body).collect();
                if dynamic_change(&texts.join(" ")).is_some() {
                    let what = "a function that can change tables or types".to_owned();
                    self.left_out.push((what, here));
                }
            }
            [Keyword::CREATE, Keyword::INDEX, ..]
            | [Keyword::CREATE, Keyword::UNIQUE, Keyword::INDEX, ..]
            | [Keyword::ALTER | Keyword::DROP, Keyword::INDEX, ..] => {
                self.read_index(path, tokens);
            }
            _ if start(tokens) == tokens.iter().position(|token| keyword(token).is_some()) => {
                if let Err((name, why)) = self.change(path, tokens, true) {
                    self.give_up(&name, why, &here);
                }
            }
            _ => {}
        }
    }

    /// Put a table or a type in doubt, and say why.
    fn give_up(&mut self, name: &str, why: Failure, here: &Place) {
        let why = match why {
            Failure::Exists => "an earlier migration creates it".to_owned(),
            Failure::Unclear(why) => why,
        };
        self.doubt(&why, here, |key| last(key) == last(name));
        let what = format!("a change of {name} that cannot be followed: {why}");
        self.left_out.push((what, here.clone()));
    }

    fn doubt(&mut self, why: &str, here: &Place, is_meant: impl Fn(&str) -> bool) -> bool {
        let doubt = Unreadable {
            what: format!("this migration can change it: {why}"),
            place: here.clone(),
        };
        let tables = self.tables.iter_mut().filter(|(name, _)| is_meant(name));
        let mut found = false;
        tables.for_each(|(_, table)| {
            found = true;
            table.is_unsure = true;
            let columns = table.columns.iter_mut();
            columns.for_each(|column| column.doubt = Some(doubt.clone()));
        });
        let types = self.types.iter_mut().filter(|(name, _)| is_meant(name));
        types.for_each(|(_, ty)| {
            found = true;
            ty.doubt = Some(doubt.clone());
        });
        found
    }

    /// The condition in `CREATE INDEX one ON users (name) WHERE status = 'new'`.
    fn read_index(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        match self.database.parse(tokens) {
            Ok(Statement::CreateIndex(index)) => {
                let table = find(&self.tables, &known(&index.table_name));
                let table = table.and_then(|name| self.tables.get_mut(&name));
                let (Some(table), Some(condition)) = (table, index.predicate) else {
                    return;
                };
                let name = index.name.as_ref().map(known).unwrap_or_default();
                let has = table.indexes.iter().any(|(own, ..)| *own == last(&name));
                if !(has && index.if_not_exists) {
                    let own = (last(&name).to_owned(), condition, Arc::clone(path));
                    table.indexes.push(own);
                }
            }
            Ok(Statement::AlterIndex {
                name,
                operation: AlterIndexOperation::RenameIndex { index_name },
            }) => {
                let (old, new) = (known(&name), known(&index_name));
                let indexes = self
                    .tables
                    .values_mut()
                    .flat_map(|table| &mut table.indexes);
                let renamed = indexes.filter(|(own, ..)| own == last(&old));
                renamed.for_each(|(own, ..)| last(&new).clone_into(own));
            }
            Ok(Statement::Drop { names, .. }) => {
                let names: Vec<_> = names.iter().map(known).collect();
                let is_dropped = |own: &str| names.iter().any(|name| last(name) == own);
                let tables = self.tables.values_mut();
                tables.for_each(|table| table.indexes.retain(|(own, ..)| !is_dropped(own)));
            }
            _ => {}
        }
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

    /// Doubt everything that the text names.
    fn doubt_words(&mut self, text: &str, why: &str, here: &Place) -> bool {
        let text = text.to_lowercase();
        let words: BTreeSet<_> = text
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .collect();
        self.doubt(why, here, |name| words.contains(last(name)))
    }

    fn drop_schemas(&mut self, tokens: &[TokenWithSpan]) {
        let names: BTreeSet<_> = tokens
            .iter()
            .filter_map(|token| match &token.token {
                Token::Word(word) => Some(word.value.to_lowercase()),
                _ => None,
            })
            .collect();
        let is_kept = |name: &String| {
            let schema = name.rsplit_once('.').map_or("public", |(schema, _)| schema);
            !names.contains(schema)
        };
        self.tables.retain(|name, _| is_kept(name));
        self.types.retain(|name, _| is_kept(name));
    }

    /// A text with a statement that a later `PREPARE` and `EXECUTE` run.
    fn read_prepared(&mut self, path: &Arc<Path>, tokens: &[TokenWithSpan], here: &Place) {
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
    fn read_script(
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
        let shift = |found: Location| {
            let column = if found.line == 1 {
                found.column + at.column + skipped as u64 - 1
            } else {
                found.column
            };
            Location::new(found.line + at.line - 1, column)
        };
        tokens.iter_mut().for_each(|token| {
            token.span = Span::new(shift(token.span.start), shift(token.span.end))
        });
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
            self.forget_null(&texts.join(" "));
        }
        if has(Keyword::EXECUTE) && !is_about_keys(&texts) {
            let why = "a script makes the statement";
            let found = match dynamic_change(&texts.join(" ")) {
                Some(Keyword::ALTER) => {
                    self.doubt_words(body, why, here);
                    true
                }
                found => found.is_some(),
            };
            if found {
                let what = "a script that makes statements about tables or types";
                self.left_out.push((what.to_owned(), here.clone()));
            }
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
        let is_named = |name: &str| missing.iter().any(|one| one.eq_ignore_ascii_case(name));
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

    /// Everything that has a name, with what it belongs to.
    fn names(&self) -> BTreeSet<(&str, &str)> {
        let tables = self.tables.iter().flat_map(|(name, table)| {
            let columns = table.columns.iter().map(|column| column.name.as_str());
            let rules = table.constraints.iter().map(|rule| rule.name.as_str());
            let own = columns.chain(rules).map(|found| (name.as_str(), found));
            own.chain([("", last(name))])
        });
        let types = self.types.iter().flat_map(|(name, ty)| {
            let words = match &ty.body {
                Body::Enum(words) => &words[..],
                Body::Domain(..) => &[],
            };
            let rules = ty.constraints.iter().map(|rule| rule.name.as_str());
            let own = words.iter().map(String::as_str).chain(rules);
            own.map(|found| (name.as_str(), found))
                .chain([("", last(name))])
        });
        tables.chain(types).collect()
    }

    /// Keep both states, and doubt every column and type that is not the same in them.
    fn differs_from(&mut self, before: &Self, here: &Place) -> bool {
        let doubt = Unreadable {
            what: "this migration can change it: a script does it only in some cases".to_owned(),
            place: here.clone(),
        };
        let mut found = false;
        let mut mark = |old: &mut Option<Unreadable>| {
            found = true;
            old.get_or_insert_with(|| doubt.clone());
        };
        before.tables.iter().for_each(|(name, old)| {
            let Some(table) = self.tables.get_mut(name) else {
                let mut old = old.clone();
                old.columns.iter_mut().for_each(|c| mark(&mut c.doubt));
                self.tables.insert(name.clone(), old);
                return;
            };
            let now = table.clone();
            old.columns.iter().for_each(|column| {
                if table.columns.iter().all(|c| c.name != column.name) {
                    table.columns.push(column.clone());
                }
            });
            let rules = |table: &Table, column: &str| {
                let rules = table.constraints.iter();
                rules
                    .filter(|rule| rule.mentions(column))
                    .map(|rule| rule.rule.clone())
                    .collect::<Vec<_>>()
            };
            table.columns.iter_mut().for_each(|column| {
                let was = old.columns.iter().find(|c| c.name == column.name);
                let is_now = now.columns.iter().any(|c| c.name == column.name);
                if was.is_none_or(|was| was.takes_null != column.takes_null) {
                    column.takes_null = None;
                }
                let is_same = is_now
                    && was.is_some_and(|was| was.is_same(column))
                    && rules(old, &column.name) == rules(&now, &column.name);
                if !is_same {
                    mark(&mut column.doubt);
                }
            });
        });
        self.tables
            .iter_mut()
            .filter(|(name, _)| !before.tables.contains_key(*name))
            .flat_map(|(_, table)| &mut table.columns)
            .for_each(|column| mark(&mut column.doubt));
        before.types.iter().for_each(|(name, old)| {
            let ty = self.types.entry(name.clone()).or_insert_with(|| Type {
                doubt: Some(doubt.clone()),
                ..old.clone()
            });
            let rules = |ty: &Type| {
                let rules = ty.constraints.iter();
                rules.map(|rule| rule.rule.clone()).collect::<Vec<_>>()
            };
            if ty.body != old.body
                || rules(ty) != rules(old)
                || ty.doubt.is_some() != old.doubt.is_some()
            {
                mark(&mut ty.doubt);
            }
        });
        self.types
            .iter_mut()
            .filter(|(name, _)| !before.types.contains_key(*name))
            .for_each(|(_, ty)| mark(&mut ty.doubt));
        found
    }

    /// Apply a statement about a table or a type. An error has the name of what stays unclear.
    fn change(
        &mut self,
        path: &Arc<Path>,
        tokens: &[TokenWithSpan],
        replaces: bool,
    ) -> Result<(), (String, Failure)> {
        let mut tokens: Vec<_> = tokens
            .iter()
            .filter(|token| !matches!(token.token, Token::Whitespace(_)))
            .cloned()
            .collect();
        let is_alter = tokens.first().and_then(keyword) == Some(Keyword::ALTER);
        let is_domain = tokens.get(1).and_then(keyword) == Some(Keyword::DOMAIN);
        if is_alter && is_domain {
            // The parser does not know it. Its changes look like those of a table.
            tokens[1].token = Token::make_keyword("TABLE");
            let at = head_length(&tokens);
            let word = |at: usize| tokens.get(at).and_then(keyword);
            // `SET DEFAULT 'a'` is about the value, as it is after `ALTER COLUMN x`.
            if matches!(word(at), Some(Keyword::SET | Keyword::DROP))
                && matches!(word(at + 1), Some(Keyword::DEFAULT | Keyword::NOT))
            {
                let words = [
                    Token::make_keyword("ALTER"),
                    Token::make_keyword("COLUMN"),
                    Token::make_word("value", None),
                ];
                let span = tokens[at].span;
                tokens.splice(at..at, words.map(|token| TokenWithSpan::new(token, span)));
            }
        }
        if is_alter && self.database.is_mysql() {
            let length = head_length(&tokens);
            if let Some(at) = condition(&tokens[length.min(tokens.len())..]) {
                let all = parts(&tokens);
                if let [first, others @ ..] = &all[..]
                    && !others.is_empty()
                {
                    self.change(path, first, replaces)?;
                    return others.iter().try_for_each(|part| {
                        self.change(path, &[&first[..length], part].concat(), replaces)
                    });
                }
                let at = length + at;
                let is_not = is_word(&tokens[at + 1], "NOT");
                let end = at + if is_not { 3 } else { 2 };
                let own = match tokens.get(end).map(|token| &token.token) {
                    Some(Token::Word(word)) => word.value.to_lowercase(),
                    _ => String::new(),
                };
                let table = find(&self.tables, &name_of(&tokens));
                let table = table.and_then(|name| self.tables.get(&name));
                let is_there = table.is_some_and(|table| {
                    let mut names = table.columns.iter().map(|column| &column.name);
                    let mut rules = table.constraints.iter().map(|rule| &rule.name);
                    names.any(|name| *name == own) || rules.any(|name| *name == own)
                });
                if is_there == is_not {
                    return Ok(());
                }
                tokens.drain(at..end);
            }
        }
        let statement = match self.database.parse(&tokens) {
            Ok(statement) => statement,
            Err(err) => {
                let name = name_of(&tokens);
                if is_alter {
                    let all = parts(&tokens);
                    // The parser can know the other changes.
                    if let [first, others @ ..] = &all[..]
                        && !others.is_empty()
                    {
                        let length = head_length(first);
                        self.change(path, first, replaces)?;
                        return others.iter().try_for_each(|part| {
                            self.change(path, &[&first[..length], part].concat(), replaces)
                        });
                    }
                    if !can_change(&tokens[head_length(&tokens)..]) {
                        return Ok(());
                    }
                }
                if !is_alter {
                    self.ignored.insert(name.clone());
                }
                return Err((name, Failure::Unclear(err.to_string())));
            }
        };
        match statement {
            Statement::CreateTable(table) => {
                let name = known(&table.name);
                let result = self.create_table(path, &name, &table, replaces);
                result.map_err(|why| (name, why))
            }
            Statement::CreateType {
                name,
                representation: Some(UserDefinedTypeRepresentation::Enum { labels }),
            } => {
                let words = labels.into_iter().map(|label| label.value).collect();
                self.create_type(path, &name, Body::Enum(words), &[], replaces)
            }
            Statement::CreateDomain(domain) => {
                let base = Box::new(plain_type(&domain.data_type));
                let body = Body::Domain(base, domain.default.clone().map(Box::new));
                self.create_type(path, &domain.name, body, &domain.constraints, replaces)
            }
            Statement::RenameTable(renames) => renames.iter().try_for_each(|rename| {
                let old = known(&rename.old_name);
                let table_name = RenameTableNameKind::To(rename.new_name.clone());
                let operation = AlterTableOperation::RenameTable { table_name };
                let result = self.alter_table(path, &old, &operation, false);
                result.map(|_| ()).map_err(|why| (old, why))
            }),
            Statement::AlterType(alter) => {
                let name = known(&alter.name);
                self.alter_type(&name, alter.operation)
                    .map_err(|why| (name, why))
            }
            Statement::AlterTable(alter) => {
                let name = known(&alter.name);
                let result =
                    alter
                        .operations
                        .iter()
                        .try_fold(name.clone(), |current, operation| {
                            if is_domain {
                                self.alter_domain(path, &current, operation)
                            } else {
                                self.alter_table(path, &current, operation, alter.if_exists)
                            }
                        });
                result.map(|_| ()).map_err(|why| (name, why))
            }
            Statement::Drop {
                object_type,
                names,
                cascade,
                ..
            } => names.iter().try_for_each(|name| {
                let is_table = object_type == ObjectType::Table;
                self.drop_item(&known(name), is_table, cascade)
            }),
            Statement::DropDomain(domain) => {
                self.drop_item(&known(&domain.name), false, domain.drop_behavior.is_some())
            }
            // Such as a type with several fields, which has no rule.
            _ => Ok(()),
        }
    }

    fn create_type(
        &mut self,
        path: &Arc<Path>,
        name: &ObjectName,
        body: Body,
        constraints: &[TableConstraint],
        replaces: bool,
    ) -> Result<(), (String, Failure)> {
        let found = known(name);
        if self.types.contains_key(&found) && !replaces {
            return Err((found, Failure::Exists));
        }
        let ty = Type {
            place: place(path, name.span()),
            body,
            constraints: Vec::new(),
            doubt: None,
        };
        self.types.insert(found.clone(), ty);
        for rule in constraints {
            let rule = self.named(&found, &[], rule, None, path);
            if let Some(ty) = self.types.get_mut(&found) {
                ty.constraints.push(rule);
            }
        }
        Ok(())
    }

    fn create_table(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        table: &CreateTable,
        replaces: bool,
    ) -> Result<(), Failure> {
        // A partition has the columns and rules of its table.
        if table.temporary || table.partition_of.is_some() {
            self.ignored.insert(name.to_owned());
            return Ok(());
        }
        if self.tables.contains_key(name) {
            if table.if_not_exists {
                return Ok(());
            }
            if !replaces {
                return Err(Failure::Exists);
            }
        }
        self.ignored.remove(name);
        let created = Table {
            place: place(path, table.name.span()),
            columns: Vec::new(),
            constraints: Vec::new(),
            collation: table_collation(&table.table_options.to_string()),
            has_others: table.query.is_some() || table.like.is_some() || table.inherits.is_some(),
            is_unsure: false,
            indexes: Vec::new(),
        };
        if self.copy_table(name, &created, table.like.as_ref()) {
            return Ok(());
        }
        self.tables.insert(name.to_owned(), created);
        let (columns, rules) = (table.columns.iter(), table.constraints.iter());
        // The names of the rules depend on their order.
        let is_late = self.database == Database::Cockroach;
        columns.clone().try_for_each(|column| {
            self.push_column(path, name, column)?;
            if is_late {
                Ok(())
            } else {
                self.own_rules(path, name, column)
            }
        })?;
        rules
            .clone()
            .try_for_each(|rule| self.constrain(path, name, rule, None))?;
        if is_late {
            columns
                .clone()
                .try_for_each(|column| self.own_rules(path, name, column))?;
        }
        if self.database == Database::Mysql {
            self.count_rules(name, table);
        }
        Ok(())
    }

    /// MySQL counts the rules without a name in the order of the text, also those between the columns.
    fn count_rules(&mut self, name: &str, table: &CreateTable) {
        let columns = table.columns.iter().flat_map(|column| &column.options);
        let own = columns.filter_map(|option| option.name.as_ref());
        let rules = table.constraints.iter().filter_map(|rule| match rule {
            TableConstraint::Check(check) => check.name.as_ref(),
            _ => None,
        });
        let named: Vec<_> = own.chain(rules).map(lower).collect();
        let Some(created) = self.tables.get_mut(name) else {
            return;
        };
        let mut unnamed: Vec<_> = created
            .constraints
            .iter_mut()
            .filter(|rule| !named.contains(&rule.name))
            .filter_map(|rule| match &rule.rule {
                TableConstraint::Check(check) => Some((check.expr.span().start, &mut rule.name)),
                _ => None,
            })
            .collect();
        unnamed.sort_by_key(|(start, _)| *start);
        let numbers = (1..).zip(unnamed);
        numbers.for_each(|(at, (_, rule))| *rule = format!("{}_chk_{at}", last(name)));
    }

    /// `CREATE TABLE a LIKE b` in MySQL has the columns and rules of `b`.
    fn copy_table(&mut self, name: &str, new: &Table, like: Option<&CreateTableLikeKind>) -> bool {
        let Some(CreateTableLikeKind::Plain(like)) = like else {
            return false;
        };
        let found = find(&self.tables, &known(&like.name));
        let Some(table) = found.as_ref().and_then(|found| self.tables.get(found)) else {
            return false;
        };
        let mut copy = Table {
            place: new.place.clone(),
            ..table.clone()
        };
        let is_check = |rule: &Constraint| matches!(rule.rule, TableConstraint::Check(_));
        copy.constraints.retain(is_check);
        if self.database == Database::Mariadb {
            self.tables.insert(name.to_owned(), copy);
            return true;
        }
        // MySQL counts them in the order of their old names.
        // shortcut: a rule with `NOT ENFORCED` counts too. Keep such rules if a copied table has one.
        copy.constraints.sort_by(|a, b| a.name.cmp(&b.name));
        let rules = copy.constraints.iter_mut().enumerate();
        rules.for_each(|(at, rule)| rule.name = format!("{}_chk_{}", last(name), at + 1));
        self.tables.insert(name.to_owned(), copy);
        true
    }

    fn table(&mut self, name: &str) -> Result<&mut Table, Failure> {
        self.tables
            .get_mut(name)
            .ok_or_else(|| Failure::from(NOT_CREATED))
    }

    fn add_column(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        self.push_column(path, table, column)?;
        self.own_rules(path, table, column)
    }

    fn push_column(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        let database = self.database;
        let options = || column.options.iter().map(|option| &option.option);
        let default = default_of(path, options());
        let added = Column {
            name: lower(&column.name),
            place: place(path, column.name.span),
            data_type: plain_type(&column.data_type),
            default,
            collation: database.collation(options(), self.table(table)?.collation.as_deref()),
            doubt: None,
            takes_null: Database::takes_null(&column.data_type, options()),
            is_computed: is_computed(options()),
            is_filled: database.fills(&column.data_type, options())
                && default_of(path, options()).is_none(),
            is_key: options().any(|option| matches!(option, ColumnOption::PrimaryKey(_))),
        };
        self.table(table)?.columns.push(added);
        Ok(())
    }

    /// The rules after a column.
    fn own_rules(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        column: &ColumnDef,
    ) -> Result<(), Failure> {
        let is_maria = self.database == Database::Mariadb;
        column.options.iter().try_for_each(|option| {
            let rule = match &option.option {
                ColumnOption::Check(check) if is_maria => {
                    let rule = TableConstraint::Check(check.clone());
                    let name = Ident::new(column_rule(&lower(&column.name)));
                    return self.constrain(path, table, &rule, Some(&name));
                }
                ColumnOption::Check(check) => TableConstraint::Check(check.clone()),
                ColumnOption::ForeignKey(key) => {
                    let mut key = key.clone();
                    key.columns = vec![column.name.clone()];
                    TableConstraint::ForeignKey(key)
                }
                _ => return Ok(()),
            };
            self.constrain(path, table, &rule, option.name.as_ref())
        })
    }

    fn constrain(
        &mut self,
        path: &Arc<Path>,
        table: &str,
        rule: &TableConstraint,
        name: Option<&Ident>,
    ) -> Result<(), Failure> {
        if let TableConstraint::PrimaryKey(key) = rule {
            let named = key.columns.iter().filter_map(|one| match &one.column.expr {
                Expr::Identifier(name) => Some(lower(name)),
                _ => None,
            });
            let named: Vec<_> = named.collect();
            let columns = self.table(table)?.columns.iter_mut();
            columns
                .filter(|one| named.contains(&one.name))
                .for_each(|one| {
                    one.is_key = true;
                    one.takes_null = Some(false);
                });
        }
        let is_kept = match rule {
            TableConstraint::Check(check) => check.enforced != Some(false),
            TableConstraint::ForeignKey(_) => true,
            _ => false,
        };
        if !is_kept {
            return Ok(());
        }
        let columns: Vec<_> = self
            .table(table)?
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        let rule = self.named(table, &columns, rule, name, path);
        let table = self.table(table)?;
        // A script can have dropped a foreign key before.
        if matches!(rule.rule, TableConstraint::ForeignKey(_)) {
            table.constraints.retain(|other| other.name != rule.name);
        }
        if table
            .constraints
            .iter()
            .any(|other| other.name == rule.name)
        {
            return Err(Failure::Exists);
        }
        table.constraints.push(rule);
        Ok(())
    }

    /// The rule with its name. PostgreSQL makes one, and a later migration can use it.
    /// shortcut: PostgreSQL cuts a name after 63 bytes. Do it here too when `DROP CONSTRAINT` does not
    /// find such a long name. Until then, its table is in doubt.
    fn named(
        &self,
        owner: &str,
        columns: &[String],
        rule: &TableConstraint,
        name: Option<&Ident>,
        path: &Arc<Path>,
    ) -> Constraint {
        let (own, suffix, used) = match rule {
            TableConstraint::Check(check) => {
                let used: Vec<_> = columns
                    .iter()
                    .filter(|column| is_in(&check.expr, column))
                    .cloned()
                    .collect();
                let used = if used.len() == 1 { used } else { Vec::new() };
                (check.name.as_ref(), "check", used)
            }
            TableConstraint::ForeignKey(key) => {
                let used = key.columns.iter().map(lower).collect();
                (key.name.as_ref(), "fkey", used)
            }
            _ => (None, "key", Vec::new()),
        };
        let name = name.or(own).map(lower).unwrap_or_else(|| {
            let schema = |name: &str| name.rsplit_once('.').map(|(schema, _)| schema.to_owned());
            let tables = self.tables.iter().map(|(name, t)| (name, &t.constraints));
            let types = self.types.iter().map(|(name, t)| (name, &t.constraints));
            let taken: BTreeSet<_> = tables
                .chain(types)
                .filter(|(name, _)| schema(name) == schema(owner))
                .flat_map(|(_, rules)| rules.iter().map(|rule| rule.name.as_str()))
                .collect();
            let is_check = suffix == "check";
            let own = || self.tables.get(owner).into_iter();
            let own = || own().flat_map(|table| table.constraints.iter().map(|rule| &rule.name));
            if self.database == Database::Mariadb && is_check {
                // The first number that is free in this table.
                let mut names = (1..).map(|at| format!("constraint_{at}"));
                let free = names.find(|name| !own().any(|own| own == name));
                return free.unwrap_or_default();
            }
            if let (Database::Cockroach, TableConstraint::Check(check)) = (self.database, rule) {
                // `check_a_b`, in the order of the text.
                let mut first = "check".to_owned();
                let mut used = BTreeSet::new();
                let _ = visit_expressions(&check.expr, |expr| {
                    if let Expr::Identifier(name) = expr
                        && columns.contains(&lower(name))
                        && used.insert(lower(name))
                    {
                        first = format!("{first}_{}", lower(name));
                    }
                    ControlFlow::<()>::Continue(())
                });
                let numbered = (1..).map(|at| format!("{first}{at}"));
                let mut names = std::iter::once(first.clone()).chain(numbered);
                let free = names.find(|name| !own().any(|own| own == name));
                return free.unwrap_or_default();
            }
            let parts: Vec<_> = std::iter::once(last(owner))
                .chain(used.iter().map(String::as_str))
                .chain([suffix])
                .collect();
            if self.database.is_mysql() {
                // MySQL counts them.
                let start = if suffix == "check" { "chk" } else { "ibfk" };
                let start = format!("{}_{start}_", last(owner));
                let numbers = taken
                    .iter()
                    .filter_map(|name| name.strip_prefix(&start)?.parse::<u32>().ok());
                return format!("{start}{}", numbers.max().unwrap_or(0) + 1);
            }
            let first = parts.join("_");
            let mut name = first.clone();
            let mut count = 0;
            while taken.contains(name.as_str()) {
                count += 1;
                name = format!("{first}{count}");
            }
            name
        });
        Constraint {
            name,
            rule: rule.clone(),
            path: Arc::clone(path),
        }
    }

    fn alter_type(&mut self, name: &str, operation: AlterTypeOperation) -> Result<(), Failure> {
        let found = find(&self.types, name).ok_or_else(|| Failure::from(NOT_CREATED))?;
        if let AlterTypeOperation::Rename(rename) = &operation {
            return self.rename_type(&found, &lower(&rename.new_name));
        }
        let Some(Type {
            body: Body::Enum(words),
            ..
        }) = self.types.get_mut(&found)
        else {
            return Err("it is no enum".into());
        };
        match operation {
            AlterTypeOperation::AddValue(add) => {
                if !words.contains(&add.value.value) {
                    words.push(add.value.value);
                }
            }
            AlterTypeOperation::RenameValue(rename) => {
                let (from, to) = (rename.from.value, rename.to.value);
                let word = words.iter_mut().find(|word| **word == from);
                word.ok_or_else(|| Failure::from("it does not have this value"))?
                    .clone_from(&to);
                self.rename_default(&found, &from, &to);
            }
            AlterTypeOperation::Rename(_) => {}
        }
        Ok(())
    }

    /// PostgreSQL keeps the value of a default, not its text.
    fn rename_default(&mut self, ty: &str, from: &str, to: &str) {
        let types = self.types.clone();
        let columns = self
            .tables
            .values_mut()
            .flat_map(|table| &mut table.columns);
        columns.for_each(|column| {
            let name = type_name(&mut column.data_type).map(|name| key(name));
            let is_it = name.and_then(|name| find(&types, &name)).as_deref() == Some(ty);
            let Some((value, _)) = column.default.as_mut().filter(|_| is_it) else {
                return;
            };
            let _ = visit_expressions_mut(value, |expr| {
                if let Expr::Value(value) = expr
                    && let Value::SingleQuotedString(text) = &mut value.value
                    && text == from
                {
                    to.clone_into(text);
                }
                ControlFlow::<()>::Continue(())
            });
        });
    }

    fn rename_type(&mut self, found: &str, name: &str) -> Result<(), Failure> {
        let new = beside(found, name);
        if self.types.contains_key(&new) {
            return Err(Failure::Exists);
        }
        let all = self.types.clone();
        let is_it = |name: &ObjectName| find(&all, &key(name)).as_deref() == Some(found);
        let columns = self
            .tables
            .values_mut()
            .flat_map(|table| &mut table.columns);
        let bases = self.types.values_mut().filter_map(|ty| match &mut ty.body {
            Body::Domain(base, _) => Some(&mut **base),
            Body::Enum(_) => None,
        });
        columns
            .map(|column| &mut column.data_type)
            .chain(bases)
            .filter_map(type_name)
            .filter(|name| is_it(name))
            .for_each(|name| *name = object(&new));
        if let Some(ty) = self.types.remove(found) {
            self.types.insert(new, ty);
        }
        Ok(())
    }

    /// The result is the name after the change.
    fn alter_domain(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        operation: &AlterTableOperation,
    ) -> Result<String, Failure> {
        let found = find(&self.types, name).ok_or_else(|| Failure::from(NOT_CREATED))?;
        if let AlterTableOperation::RenameTable { table_name } = operation {
            let (RenameTableNameKind::As(new) | RenameTableNameKind::To(new)) = table_name;
            let new = known(new);
            self.rename_type(&found, last(&new))?;
            return Ok(beside(&found, last(&new)));
        }
        let added = match operation {
            AlterTableOperation::AddConstraint { constraint, .. } => {
                Some(self.named(&found, &[], constraint, None, path))
            }
            _ => None,
        };
        let ty = self.types.get_mut(&found);
        let Type {
            constraints: rules,
            body,
            ..
        } = ty.ok_or_else(|| Failure::from(NOT_CREATED))?;
        match operation {
            AlterTableOperation::AlterColumn { op, .. } => {
                let Body::Domain(_, default) = body else {
                    return Err("it is no domain".into());
                };
                match op {
                    AlterColumnOperation::SetDefault { value } => {
                        *default = Some(Box::new(value.clone()));
                    }
                    AlterColumnOperation::DropDefault => *default = None,
                    _ => {}
                }
            }
            AlterTableOperation::AddConstraint { .. } => rules.extend(added),
            AlterTableOperation::DropConstraint {
                name, if_exists, ..
            } => drop_rule(rules, &lower(name), *if_exists)?,
            AlterTableOperation::RenameConstraint { old_name, new_name } => {
                rename_rule(rules, old_name, new_name);
            }
            _ => {}
        }
        Ok(found)
    }

    /// The result is the name after the change.
    fn alter_table(
        &mut self,
        path: &Arc<Path>,
        name: &str,
        operation: &AlterTableOperation,
        if_exists: bool,
    ) -> Result<String, Failure> {
        use AlterTableOperation as Op;
        let is_change = matches!(
            operation,
            Op::AddConstraint { .. }
                | Op::AddColumn { .. }
                | Op::DropColumn { .. }
                | Op::DropConstraint { .. }
                | Op::RenameColumn { .. }
                | Op::RenameTable { .. }
                | Op::RenameConstraint { .. }
                | Op::AlterColumn { .. }
                | Op::ModifyColumn { .. }
                | Op::ChangeColumn { .. }
                | Op::DropForeignKey { .. }
        );
        if !is_change || self.ignored.contains(name) {
            return Ok(name.to_owned());
        }
        let Some(name) = find(&self.tables, name) else {
            let is_similar = self.tables.keys().any(|key| last(key) == last(name));
            return if if_exists && !is_similar {
                Ok(name.to_owned())
            } else {
                Err(NOT_CREATED.into())
            };
        };
        let database = self.database;
        let table = self.table(&name)?;
        let has_column =
            |table: &Table, column: &str| table.columns.iter().any(|c| c.name == column);
        match operation {
            Op::AddConstraint { constraint, .. } => {
                self.constrain(path, &name, constraint, None)?
            }
            Op::AddColumn {
                if_not_exists,
                column_def,
                ..
            } => {
                if !has_column(table, &lower(&column_def.name)) {
                    self.add_column(path, &name, column_def)?;
                } else if !if_not_exists {
                    return Err(Failure::Exists);
                }
            }
            Op::DropColumn {
                column_names,
                if_exists,
                ..
            } => column_names.iter().map(lower).try_for_each(|column| {
                if !has_column(table, &column) && !if_exists && !table.has_others {
                    return Err(Failure::from("no earlier migration creates the column"));
                }
                table.columns.retain(|c| c.name != column);
                table.constraints.retain(|rule| !rule.mentions(&column));
                Ok(())
            })?,
            Op::DropConstraint {
                name, if_exists, ..
            } => drop_rule(&mut table.constraints, &lower(name), *if_exists)?,
            Op::DropForeignKey { name, .. } => {
                table.constraints.retain(|rule| rule.name != lower(name));
            }
            Op::RenameConstraint { old_name, new_name } => {
                rename_rule(&mut table.constraints, old_name, new_name);
            }
            // A column that a query made is not known.
            Op::RenameColumn {
                old_column_name: column,
                ..
            }
            | Op::AlterColumn {
                column_name: column,
                ..
            }
            | Op::ModifyColumn {
                col_name: column, ..
            }
            | Op::ChangeColumn {
                old_name: column, ..
            } if table.has_others && !has_column(table, &lower(column)) => {}
            Op::RenameColumn {
                old_column_name,
                new_column_name,
            } => {
                table.rename_column(path, old_column_name, new_column_name)?;
            }
            Op::ModifyColumn {
                col_name: old,
                data_type,
                options,
                ..
            }
            | Op::ChangeColumn {
                old_name: old,
                data_type,
                options,
                ..
            } => {
                let new = match operation {
                    Op::ChangeColumn { new_name, .. } => new_name,
                    _ => old,
                };
                if lower(new) != lower(old) {
                    table.rename_column(path, old, new)?;
                }
                let collation = table.collation.clone();
                let column = table.column(new)?;
                column.place = place(path, new.span);
                column.data_type = plain_type(data_type);
                column.default = default_of(path, options.iter());
                let takes_null = Database::takes_null(data_type, options.iter());
                column.takes_null = if column.is_key {
                    Some(false)
                } else {
                    takes_null
                };
                column.is_computed = is_computed(options.iter());
                column.is_filled =
                    database.fills(data_type, options.iter()) && column.default.is_none();
                column.collation = database.collation(options.iter(), collation.as_deref());
                column.doubt = None;
                let own = Ident::new(column_rule(&lower(new)));
                table.constraints.retain(|rule| rule.name != own.value);
                let own = (database == Database::Mariadb).then_some(&own);
                options.iter().try_for_each(|option| match option {
                    ColumnOption::Check(check) => {
                        let rule = TableConstraint::Check(check.clone());
                        self.constrain(path, &name, &rule, own)
                    }
                    _ => Ok(()),
                })?;
            }
            Op::AlterColumn { column_name, op } => {
                let column = table.column(column_name)?;
                match op {
                    AlterColumnOperation::SetDefault { value } => {
                        column.default = Some((value.clone(), Arc::clone(path)));
                    }
                    AlterColumnOperation::DropDefault => column.default = None,
                    AlterColumnOperation::SetNotNull => column.takes_null = Some(false),
                    AlterColumnOperation::DropNotNull => column.takes_null = Some(true),
                    AlterColumnOperation::SetDataType { data_type, .. } => {
                        column.data_type = plain_type(data_type);
                    }
                    AlterColumnOperation::AddGenerated { .. } => column.is_filled = true,
                    AlterColumnOperation::GenericOptions { .. } => {}
                }
            }
            Op::RenameTable { table_name } => {
                let (RenameTableNameKind::As(new) | RenameTableNameKind::To(new)) = table_name;
                let new = beside(&name, last(&known(new)));
                if self.tables.contains_key(&new) {
                    return Err(Failure::Exists);
                }
                if let Some(mut table) = self.tables.remove(&name) {
                    if database.is_mysql() {
                        // The names that MySQL made follow the table.
                        let start = |table: &str| format!("{}_chk_", last(table));
                        table.constraints.iter_mut().for_each(|rule| {
                            if let Some(rest) = rule.name.strip_prefix(&start(&name)) {
                                rule.name = format!("{}{rest}", start(&new));
                            }
                        });
                    }
                    self.tables.insert(new.clone(), table);
                }
                let rules = self.tables.values_mut().flat_map(|t| &mut t.constraints);
                rules.for_each(|rule| match &mut rule.rule {
                    TableConstraint::ForeignKey(key) if known(&key.foreign_table) == name => {
                        key.foreign_table = object(&new);
                    }
                    _ => {}
                });
                return Ok(new);
            }
            _ => {}
        }
        Ok(name)
    }

    fn drop_item(
        &mut self,
        name: &str,
        is_table: bool,
        cascade: bool,
    ) -> Result<(), (String, Failure)> {
        if self.ignored.remove(name) {
            return Ok(());
        }
        let (found, is_similar) = if is_table {
            let mut keys = self.tables.keys();
            (
                find(&self.tables, name),
                keys.any(|key| last(key) == last(name)),
            )
        } else {
            let mut keys = self.types.keys();
            (
                find(&self.types, name),
                keys.any(|key| last(key) == last(name)),
            )
        };
        let Some(found) = found else {
            // `old.users` can be `users`, if a migration sets where names go.
            return if is_similar {
                Err((name.to_owned(), NOT_CREATED.into()))
            } else {
                Ok(())
            };
        };
        if is_table {
            self.tables.remove(&found);
            let is_to_it = |rule: &Constraint| match &rule.rule {
                TableConstraint::ForeignKey(key) => known(&key.foreign_table) == found,
                _ => false,
            };
            self.tables
                .values_mut()
                .for_each(|table| table.constraints.retain(|rule| !is_to_it(rule)));
            return Ok(());
        }
        if cascade {
            let types = self.types.clone();
            self.tables.values_mut().for_each(|table| {
                table.columns.retain_mut(|column| {
                    let ty = type_name(&mut column.data_type).map(|name| key(name));
                    ty.and_then(|ty| find(&types, &ty)).as_ref() != Some(&found)
                });
            });
        }
        self.types.remove(&found);
        Ok(())
    }

    /// Give the tables and types to the schema.
    pub fn finish(self, schema: &mut Schema) {
        self.types.into_iter().for_each(|(name, ty)| {
            let checks = ty.constraints.into_iter().filter_map(|rule| {
                let TableConstraint::Check(check) = rule.rule else {
                    return None;
                };
                Some((*check.expr, rule.path))
            });
            let checks = checks.collect();
            let mut item = match ty.body {
                Body::Enum(words) => sql::Item::listed(ty.place, words),
                Body::Domain(base, default) => {
                    let path = Arc::clone(&ty.place.path);
                    let default = default.map(|value| (*value, path));
                    sql::Item::new(schema.database, ty.place, None, &base, checks, default)
                }
            };
            item.doubt = ty.doubt;
            schema.items.insert(name, item);
        });
        self.tables.into_iter().for_each(|(name, table)| {
            let has_all = !table.has_others && !table.is_unsure;
            schema.tables.insert(name.clone(), has_all);
            let conditions = table.indexes.iter();
            let conditions = conditions
                .map(|(_, condition, path)| (name.clone(), condition.clone(), Arc::clone(path)));
            schema.conditions.extend(conditions);
            if table.has_others {
                let what = format!("{name}: columns that a query or another table makes");
                schema.left_out.push((what, table.place));
            }
            let columns: Vec<_> = table.columns.iter().map(|c| Ident::new(&c.name)).collect();
            table.columns.into_iter().for_each(|column| {
                let named = Some(column.name.as_str());
                let (data_type, default) = (&column.data_type, column.default);
                let mut item = sql::Item::new(
                    schema.database,
                    column.place,
                    named,
                    data_type,
                    Vec::new(),
                    default,
                );
                item.compare_with(column.collation);
                item.doubt = column.doubt;
                item.takes_null = column.takes_null;
                item.is_filled = column.is_filled || column.is_key;
                item.is_computed = column.is_computed;
                let key = format!("{name}.{}", column.name);
                schema.items.insert(key, item);
            });
            table
                .constraints
                .iter()
                .for_each(|rule| schema.constrain(&rule.path, &name, &columns, &rule.rule));
        });
        schema.left_out.extend(self.left_out);
        schema.triggered.extend(self.triggered);
        schema.uniques.extend(self.uniques);
        schema.dropped = self.dropped;
    }
}

/// Where `IF EXISTS` or `IF NOT EXISTS` is. MariaDB has it for each change of a table, and the parser
/// does not know that.
fn condition(tokens: &[TokenWithSpan]) -> Option<usize> {
    let is_it = |pair: &[TokenWithSpan]| {
        is_word(&pair[0], "IF") && (is_word(&pair[1], "EXISTS") || is_word(&pair[1], "NOT"))
    };
    tokens.windows(2).position(is_it)
}

/// The name in a statement such as `ALTER TABLE IF EXISTS ONLY app.users`.
fn name_of(tokens: &[TokenWithSpan]) -> String {
    let skipped = [Keyword::IF, Keyword::NOT, Keyword::EXISTS, Keyword::ONLY];
    let mut words = tokens
        .iter()
        .filter(|token| !matches!(token.token, Token::Whitespace(_)))
        .skip_while(|token| !keyword(token).is_some_and(|word| OBJECTS.contains(&word)))
        .skip(1)
        .skip_while(|token| keyword(token).is_some_and(|word| skipped.contains(&word)))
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

fn drop_rule(rules: &mut Vec<Constraint>, name: &str, if_exists: bool) -> Result<(), Failure> {
    let count = rules.len();
    rules.retain(|rule| rule.name != name);
    // Keys have names too, and are not kept here.
    let is_key = ["_pkey", "_key", "_pk", "_unique", "_uq", "_excl"]
        .iter()
        .any(|end| name.ends_with(end));
    let is_unclear = rules.len() == count
        && !if_exists
        && !is_key
        && rules
            .iter()
            .any(|rule| matches!(rule.rule, TableConstraint::Check(_)));
    if is_unclear {
        return Err(Failure::Unclear(format!(
            "no earlier migration creates the rule {name}"
        )));
    }
    Ok(())
}

fn rename_rule(rules: &mut [Constraint], old: &Ident, new: &Ident) {
    let found = rules.iter_mut().find(|rule| rule.name == lower(old));
    if let Some(rule) = found {
        rule.name = lower(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_decide_the_order() {
        let mut names = [
            "V10__a.sql",
            "V2__b.sql",
            "20230102_c.sql",
            "20230101/up.sql",
        ];
        names.sort_by_cached_key(|name| order(Path::new(name)));
        let expected = [
            "20230101/up.sql",
            "20230102_c.sql",
            "V2__b.sql",
            "V10__a.sql",
        ];
        assert_eq!(names, expected);
    }

    #[test]
    fn folders_have_the_order_of_their_tool() {
        let sorted = |expected: &[&str]| {
            let mut names = expected.to_vec();
            names.reverse();
            names.sort_by_cached_key(|name| order(Path::new(name)));
            assert_eq!(names, expected);
        };
        // Prisma
        sorted(&[
            "m/0_init/migration.sql",
            "m/20250409154352_a/migration.sql",
            "m/20250625_b/migration.sql",
            "m/20250701000000_c/migration.sql",
        ]);
        // Diesel
        sorted(&[
            "m/00000000000000_setup/up.sql",
            "m/20140924113530_a/up.sql",
            "m/2017-09-23-182408_b/up.sql",
            "m/2017-09-23-182408-0001_c/up.sql",
            "m/2024-10-24-133507_d/up.sql",
        ]);
    }

    #[test]
    fn an_index_can_get_another_name() {
        let mut found = Migrations::default();
        let text = "CREATE TABLE a (x text);
            CREATE INDEX one ON a (x) WHERE x = 'b';
            CREATE INDEX two ON a (x) WHERE x = 'c';
            ALTER INDEX one RENAME TO three;
            DROP INDEX three;";
        found.read(&Arc::from(Path::new("1.sql")), text);
        let indexes = found.tables.values().flat_map(|table| &table.indexes);
        let names: Vec<_> = indexes.map(|(name, ..)| name.as_str()).collect();
        assert_eq!(names, ["two"]);
    }

    #[test]
    fn a_rule_gets_the_name_that_postgresql_gives_it() {
        let mut found = Migrations::default();
        let text = "CREATE TABLE app.a (
              x int CHECK (x > 0) CHECK (x < 9) CONSTRAINT own CHECK (x <> 5),
              y int CHECK (y > x),
              z int REFERENCES app.b (id)
            );";
        found.read(&Arc::from(Path::new("1.sql")), text);
        let rules = found.tables.values().flat_map(|table| &table.constraints);
        let names: Vec<_> = rules.map(|rule| rule.name.as_str()).collect();
        assert_eq!(
            names,
            ["a_x_check", "a_x_check1", "own", "a_check", "a_z_fkey"]
        );
    }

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
