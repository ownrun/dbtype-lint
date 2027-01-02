//! Compare every column with its field, also without a rule: whether both can hold NULL, whether every
//! number and text fits, and whether the column is there at all.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::Language;
use crate::compare::{is_table, label, plain};
use crate::report::{Finding, Kind, Place};
use crate::rust::{Crate, Field, Held};
use crate::sql::database::{Database, is_same_name};
use crate::sql::migrations::last;
use crate::sql::{Item, Schema};
use crate::values::amount::Amounts;
use crate::values::rule::{Rule, quoted};

/// What the language itself holds in a field.
#[derive(Debug, Clone)]
pub enum Basic {
    Text,
    Whole(Amounts),
    Bool,
    Bytes,
}

impl Basic {
    pub fn of(values: &Values) -> Self {
        match values {
            Values::Text(_) => Self::Text,
            Values::Number(amounts) => Self::Whole(amounts.clone()),
            Values::Bytes(_) => Self::Bytes,
        }
    }

    const fn name(&self) -> &'static str {
        match self {
            Self::Text => "a text",
            Self::Whole(_) => "a whole number",
            Self::Bool => "a bool",
            Self::Bytes => "bytes",
        }
    }
}

/// What the code says about a field that is read from the database. Nothing if that is not certain.
#[derive(Debug, Clone, Default)]
pub struct Native {
    pub takes_null: Option<bool>,
    pub basic: Option<Basic>,
    /// The code says that this field is a column of its table.
    pub is_column: bool,
    /// Also if another struct embeds the one of this field. Without it, a `JOIN` can fill the field.
    pub is_written: bool,
    /// The most characters that the code gives to the column: `String(20)`. It is no rule for the value.
    pub longest: Option<usize>,
}

pub fn findings(schema: &Schema, source: &Crate) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    for (name, item) in &schema.items {
        let Some((table, column)) = name.rsplit_once('.') else {
            continue;
        };
        if item.is_type || item.is_array || item.doubt.is_some() || is_shared(schema, name) {
            continue;
        }
        let fields = source.fields(table, column);
        let nulls = fields
            .iter()
            .map(|field| null(schema, source, (name, item), field));
        let sizes = fields
            .iter()
            .map(|field| size(schema, source.language, (name, item), field));
        for all in [nulls.collect::<Vec<_>>(), sizes.collect()] {
            // One of two models fits, and the other one can be for another database.
            if source.has_rivals(table) && all.iter().any(Option::is_none) {
                continue;
            }
            found.extend(all.into_iter().flatten().map(|one| (name.clone(), one)));
        }
    }
    found.extend(gone(schema, source));
    let emptied = schema.emptied.iter().filter_map(|name| {
        let item = schema.items.get(name)?;
        let is_wrong = item.takes_null == Some(false) && item.doubt.is_none();
        is_wrong.then(|| {
            let title = format!("ON DELETE SET NULL can never empty {name}");
            let label = "this column is `NOT NULL`".to_owned();
            let finding = Finding {
                kind: Kind::Differ,
                rule: None,
                title,
                places: vec![(item.place.clone(), label)],
                notes: Vec::new(),
            };
            (name.clone(), finding)
        })
    });
    found.extend(emptied);
    found
}

/// Such as `old.users` next to `app.users`. The struct can be for the other one.
pub fn is_shared(schema: &Schema, column: &str) -> bool {
    let table = |name: &str| name.rsplit_once('.').map(|(table, _)| table.to_owned());
    let own = table(column).unwrap_or_default();
    schema
        .tables
        .keys()
        .any(|other| *other != own && plain(other) == plain(&own))
}

fn finding(title: String, item: &Item, sql: &str, field: &Field<'_>, code: &str) -> Finding {
    Finding {
        kind: Kind::Differ,
        rule: None,
        title,
        places: vec![
            (item.place.clone(), format!("{} {sql}", label(item))),
            (field.place.clone(), code.to_owned()),
        ],
        notes: Vec::new(),
    }
}

/// Reading NULL into such a field fails, or gives a value that its type does not have.
fn null(
    schema: &Schema,
    source: &Crate,
    (name, item): (&str, &Item),
    field: &Field<'_>,
) -> Option<Finding> {
    let refuses = |rule: &str| rule.to_uppercase().contains("IS NOT NULL");
    let has_rule = item
        .checks
        .iter()
        .any(|(rule, _)| refuses(&rule.to_string()));
    // With a default, nearly no row is NULL. A query can replace NULL with `COALESCE`.
    let has_default = item.default.as_ref();
    let has_default = has_default.is_some_and(|(value, _)| value.to_string() != "NULL");
    let column = last(name);
    let is_filled = has_default || source.replaced.contains(column);
    let takes_null =
        item.takes_null == Some(true) && !has_rule && !is_filled && !schema.is_never_null(item);
    if !takes_null || field.native.takes_null != Some(false) {
        return None;
    }
    let code = match source.language {
        Language::Rust => "this is no `Option`",
        Language::Go => "this is no pointer and no `sql.Null`",
        Language::TypeScript => "this is never null",
        Language::Java | Language::Kotlin => "this is a primitive type",
        Language::Python => "the code says that this is never `None`",
    };
    let title = format!("{name} can be NULL, and {} cannot", field.name);
    Some(finding(title, item, "has no `NOT NULL`", field, code))
}

/// A number that does not fit, or another kind of value.
fn size(
    schema: &Schema,
    language: Language,
    (name, item): (&str, &Item),
    field: &Field<'_>,
) -> Option<Finding> {
    let basic = field.native.basic.as_ref()?;
    let values = schema.values(item).ok()?;
    let sql = Basic::of(&values);
    // Go and JDBC turn most values into each other. SQLite has no sizes, and keeps any value in any
    // column.
    let is_strict = !matches!(language, Language::Go | Language::Java | Language::Kotlin)
        && schema.database != Database::Sqlite;
    match (&sql, basic) {
        (Basic::Whole(all), Basic::Whole(fits)) if schema.database != Database::Sqlite => {
            // An id in `int` is never negative, and none is larger than 64 bits.
            let most = |all: &Amounts| all.last().unwrap_or_default();
            if most(fits) >= most(all) || most(fits) >= i64::MAX.into() {
                return None;
            }
            let example = most(all);
            let title = format!("{name} holds numbers that do not fit into {}", field.name);
            let mut finding = finding(title, item, "holds more", field, "this holds less");
            finding.notes.push(format!("example: {example}"));
            Some(finding)
        }
        (Basic::Text, Basic::Whole(_) | Basic::Bool)
        | (Basic::Whole(_), Basic::Text)
        | (Basic::Bytes, Basic::Text | Basic::Whole(_) | Basic::Bool)
        | (Basic::Text | Basic::Whole(_), Basic::Bytes)
            if is_strict =>
        {
            let title = format!("{name} and {} hold other kinds of values", field.name);
            let (sql, code) = (sql.name(), basic.name());
            Some(finding(
                title,
                item,
                &format!("holds {sql}"),
                field,
                &format!("this holds {code}"),
            ))
        }
        _ => None,
    }
}

/// Columns such as `varchar(20)` without another rule, whose type in the code allows longer texts.
/// Always a `maybe`: hooks, converters, triggers and hashes can make a text shorter on its way.
pub fn lengths(schema: &Schema, source: &Crate) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    for (name, item) in &schema.items {
        let Some((table, column)) = name.rsplit_once('.') else {
            continue;
        };
        // A rule is compared as a whole, and a domain with its own type.
        let is_plain = !item.is_type && !item.has_rule() && schema.base(item).is_none();
        if !is_plain || item.is_computed || is_shared(schema, name) {
            continue;
        }
        let Ok(Values::Text(rule)) = schema.values(item) else {
            continue;
        };
        let Some(limit) = rule.longest() else {
            continue;
        };
        let fields = source.fields(table, column);
        let all = fields.iter().map(|field| longer(source, limit, field));
        let all: Vec<_> = all.collect();
        let Some((allows, mut notes)) = all.iter().flatten().next().cloned() else {
            continue;
        };
        if all.iter().any(Option::is_none) {
            if source.has_rivals(table) {
                continue;
            }
            notes.push("several types could hold it, and they do not agree".to_owned());
        }
        if schema.tables.get(table) == Some(&false) {
            notes.push("not every change of this table could be followed".to_owned());
        }
        let mut places = vec![(item.place.clone(), label(item).to_owned())];
        if let Some(place) = &item.resized {
            places.push((place.clone(), "this gives it another type".to_owned()));
        }
        for field in &fields {
            places.push((field.place.clone(), "the field".to_owned()));
            if let Held::Type(ty) = field.held
                && ty.place != field.place
            {
                places.push((ty.place.clone(), format!("the type {}", ty.name)));
            }
        }
        let characters = if limit == 1 {
            "character"
        } else {
            "characters"
        };
        let finding = Finding {
            kind: Kind::Maybe,
            rule: Some("text-length"),
            title: format!("{name} holds {limit} {characters}, and {allows}"),
            places,
            notes,
        };
        found.push((name.clone(), finding));
    }
    found
}

/// What the code allows if it is more than `limit`, with an example and what is not clear.
fn longer(source: &Crate, limit: usize, field: &Field<'_>) -> Option<(String, Vec<String>)> {
    let Held::Type(ty) = field.held else {
        let longest = field.native.longest.filter(|longest| *longest > limit)?;
        return Some((format!("{} allows {longest}", field.name), Vec::new()));
    };
    let short = Values::Text(Rule::length(0, Some(limit)));
    let reading = source.values_beside(ty, &short).ok()?;
    let unread = reading.unread.map(|unread| unread.what);
    // A length in another unit is exact for ASCII texts.
    let ascii = reading.ascii.filter(|_| unread.is_some());
    let Values::Text(rule) = ascii.unwrap_or(reading.values) else {
        return None;
    };
    if rule == Rule::any() || !rule.is_longer_than(limit) {
        return None;
    }
    let allows = match rule.longest() {
        Some(longest) => format!("{} allows {longest}", field.name),
        None => format!("{} has no limit", field.name),
    };
    let example = rule.listed_beyond(limit);
    let example = example.map(|word| {
        format!(
            "example: the column refuses {}",
            quoted(word, word.chars().count())
        )
    });
    let is_open = ty
        .is_open()
        .then_some("the code can have constants that it never stores");
    let notes = example.into_iter().chain(unread);
    Some((allows, notes.chain(is_open.map(str::to_owned)).collect()))
}

/// Fields that the code calls columns, and that their table does not have.
pub fn gone(schema: &Schema, source: &Crate) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    // Several structs of a table can embed the one with the field.
    let mut seen = BTreeSet::new();
    for (table, field) in source.columns() {
        let tables: Vec<_> = schema
            .tables
            .iter()
            .filter(|(name, _)| {
                is_table(&table, name)
                    && !source.is_beside(&table, name)
                    && source.is_exact(&table, name)
            })
            .collect();
        let [(name, has_all)] = tables[..] else {
            continue;
        };
        let prefix = format!("{name}.");
        let has = |own: &str| {
            let columns = schema.items.keys();
            let mut columns = columns.filter_map(|key| key.strip_prefix(&prefix));
            columns.any(|column| {
                plain(column) == plain(own) || is_same_name(&own.to_lowercase(), column)
            })
        };
        if !has_all || has(&field.column) {
            continue;
        }
        let place: Place = field.place.clone();
        let column = format!("{name}.{}", field.column);
        if !seen.insert((column.clone(), place.clone())) {
            continue;
        }
        let finding = Finding {
            kind: Kind::Differ,
            rule: None,
            title: format!("the table {name} has no column for {}", field.name),
            places: vec![(place, format!("there is no {column}"))],
            notes: Vec::new(),
        };
        found.push((column, finding));
    }
    found
}
