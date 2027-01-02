//! Which values an item of the schema accepts, with the types that it builds on.

use std::cell::RefCell;

use sqlparser::ast::Expr;

use crate::Values;
use crate::report::{Place, Unreadable};
use crate::sql::database::ONLY_ACCENTS;
use crate::sql::reader::Reader;
use crate::sql::{Item, Schema, ValueType};
use crate::values::rule::Rule;

impl Schema {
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
            ValueType::Named(name) if self.base(item).is_none() && !is_citext(name) => Some(name),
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
            collation: item.stored(),
        };
        // pg_dump casts a default to the type below the domain.
        let mut value = value;
        while let Expr::Cast { expr, .. } | Expr::Nested(expr) = value {
            value = expr;
        }
        let refused = match self.values(item).ok()? {
            Values::Text(rule) => {
                let text = reader.text(value).ok()?;
                // MySQL also takes the number of a word in an enum.
                let words = match &item.data_type {
                    ValueType::Known(Values::Text(words)) if item.is_list() => words.words().len(),
                    _ => 0,
                };
                let is_number = text.parse().is_ok_and(|at| (1..=words).contains(&at));
                !is_number && !item.collation.takes(&rule, &text)
            }
            Values::Number(amounts) => !amounts.has(reader.amount(value).ok()?),
            Values::Bytes(_) => false,
        };
        refused.then_some(place)
    }

    /// The type from the files that an item is based on.
    pub fn base(&self, item: &Item) -> Option<&str> {
        match &item.data_type {
            ValueType::Named(name) => self.find_type(name).filter(|found| {
                // `CREATE DOMAIN app.email AS email` builds on another type.
                let found = self.items.get(*found);
                !found.is_some_and(|found| std::ptr::eq(found, item))
            }),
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
            ValueType::Named(name) => match self.base(item) {
                Some(base) => self.odd_text(self.items.get(base)?),
                None => is_citext(name).then_some("citext ignores capitals, Rust does not"),
            },
            _ => None,
        }
    }

    /// Without the rules of the types in between.
    fn known<'a>(&'a self, item: &'a Item) -> Option<&'a Values> {
        match &item.data_type {
            ValueType::Known(values) => Some(values),
            ValueType::Named(_) => {
                let base = self.items.get(self.base(item)?)?;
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
        if let Some(doubt) = item.doubt.as_ref().or(item.retyped.as_ref()) {
            return Err(doubt.clone());
        }
        if self.base(item).is_none()
            && let Some(why) = self.odd_text(item)
        {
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
                    Values::Text(rule) if item.is_list() => {
                        let read = reader.read(check)?;
                        let mut words: Vec<_> = rule.words().into_iter().cloned().collect();
                        // The database compares them as it does in any column, but stores them as they are.
                        if words
                            .iter()
                            .any(|word| item.collation.is_unclear(&read, word))
                        {
                            return reader.refuse(check, ONLY_ACCENTS);
                        }
                        words.retain(|word| item.collation.takes(&read, word));
                        Values::Text(Rule::listed(words))
                    }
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

/// The type of an extension, which can be in a schema of its own.
fn is_citext(name: &str) -> bool {
    name.rsplit('.').next() == Some("citext")
}
