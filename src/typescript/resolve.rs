//! What a type comes down to, once all files are read.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::Literal;
use crate::typescript::{FilePath, LISTS, Shape, TypeScript, Value};

/// What a type comes down to.
#[derive(Debug, Clone)]
pub(super) enum Found {
    Values(BTreeSet<Literal>),
    Nothing,
    Plain(Values),
    Bool,
    Unknown,
}

/// A longer list is no list that somebody wrote down.
const MOST_TEXTS: usize = 1000;

impl<'a> TypeScript<'a> {
    pub(super) fn resolve(&self, shape: &Shape, path: &FilePath, depth: u8) -> Found {
        if depth > 20 {
            return Found::Unknown;
        }
        let next = |shape: &Shape| self.resolve(shape, path, depth + 1);
        let listed = |found: Option<BTreeSet<Literal>>| found.map_or(Found::Unknown, Found::Values);
        match shape {
            Shape::Literal(literal) => Found::Values(BTreeSet::from([literal.clone()])),
            Shape::Nothing => Found::Nothing,
            Shape::Plain(values) => Found::Plain(values.clone()),
            Shape::Bool => Found::Bool,
            Shape::Unknown => Found::Unknown,
            Shape::Union(parts) => self.union(parts, path, depth),
            Shape::Name(name) => match Self::one(&self.types, name, path) {
                Some((path, shape)) => self.resolve(shape, path, depth + 1),
                None => listed(self.members_of(name, path, depth)),
            },
            Shape::TypeOf(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if constant.is_exact => {
                    let literal = self.literal(&constant.value, path, depth + 1);
                    listed(literal.map(|literal| BTreeSet::from([literal])))
                }
                _ => Found::Unknown,
            },
            Shape::Template(parts) => listed(self.template(parts, path, depth)),
            Shape::Each(name, key) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if constant.is_fixed => {
                    let Value::List(items) = &constant.value else {
                        return Found::Unknown;
                    };
                    let values = items.iter().map(|item| {
                        let (_, value) = object(item)?.iter().find(|(own, _)| own == key)?;
                        self.literal(value, path, depth + 1)
                    });
                    listed(values.collect())
                }
                _ => Found::Unknown,
            },
            Shape::Field(owner, name) => self
                .field_of(owner, name, path, depth)
                .unwrap_or(Found::Unknown),
            Shape::Without(all, other, keeps) => match (next(all), next(other)) {
                (Found::Values(mut all), Found::Values(other)) => {
                    all.retain(|one| other.contains(one) == *keeps);
                    Found::Values(all)
                }
                _ => Found::Unknown,
            },
            Shape::Elements(inner) => match &**inner {
                Shape::TypeOf(name) => listed(self.elements_of(name, path, depth)),
                _ => Found::Unknown,
            },
            Shape::Keys(inner) => match &**inner {
                Shape::TypeOf(name) => listed(self.keys_of(name, path)),
                _ => Found::Unknown,
            },
            Shape::Members(inner) => match &**inner {
                Shape::TypeOf(name) => match Self::one(&self.constants, name, path) {
                    Some((path, constant)) if constant.is_fixed => {
                        let pairs = object(&constant.value).map(|pairs| {
                            let values = pairs.iter();
                            values
                                .map(|(_, value)| self.literal(value, path, depth + 1))
                                .collect()
                        });
                        listed(pairs.flatten())
                    }
                    _ => Found::Unknown,
                },
                _ => Found::Unknown,
            },
            Shape::Inferred(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if matches!(constant.value, Value::Schema(_)) => {
                    listed(self.list(&constant.value, path, depth + 1))
                }
                Some((path, _)) => self
                    .schema(name, path)
                    .map_or(Found::Unknown, |(base, _)| Found::Plain(base)),
                _ => Found::Unknown,
            },
        }
    }

    fn union(&self, parts: &[Shape], path: &FilePath, depth: u8) -> Found {
        let mut all = BTreeSet::new();
        let mut kinds = Vec::new();
        for part in parts {
            match self.resolve(part, path, depth + 1) {
                Found::Values(values) => all.extend(values),
                Found::Nothing => {}
                kind => kinds.push(kind),
            }
        }
        match (&kinds[..], all.is_empty()) {
            ([], false) => Found::Values(all),
            ([], true) => Found::Nothing,
            // `'new' | string` takes any text.
            ([one], _) => one.clone(),
            _ => Found::Unknown,
        }
    }

    /// The values of an enum: `Status` or, for one member, `Status.New`
    fn members_of(&self, name: &str, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        let (name, member) = match name.split_once('.') {
            Some((name, member)) => (name, Some(member)),
            None => (name, None),
        };
        let (path, members) = Self::one(&self.enums, name, path)?;
        let members = members
            .iter()
            .filter(|(own, _)| member.is_none_or(|member| own == member))
            .map(|(_, value)| self.literal(value, path, depth + 1));
        members.collect()
    }

    /// Every text of `${Scope}:read`.
    fn template(&self, parts: &[Shape], path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        let mut all = vec![String::new()];
        for part in parts {
            let Found::Values(values) = self.resolve(part, path, depth + 1) else {
                return None;
            };
            let longer = all.iter().flat_map(|start| {
                values.iter().map(move |value| match value {
                    Literal::Text(text) => format!("{start}{text}"),
                    Literal::Number(number) => format!("{start}{number}"),
                })
            });
            all = longer.take(MOST_TEXTS + 1).collect();
        }
        if all.len() > MOST_TEXTS {
            return None;
        }
        Some(all.into_iter().map(Literal::Text).collect())
    }

    /// `Order['status']`
    fn field_of(&self, owner: &str, name: &str, path: &FilePath, depth: u8) -> Option<Found> {
        let rows = || self.rows.iter().filter(|row| row.name == *owner);
        let near = rows().find(|row| row.place.path == *path);
        let row = near.or_else(|| rows().next().filter(|_| rows().count() == 1))?;
        let field = format!("{owner}.{name}");
        let mut columns = row.columns.iter();
        let (_, shape) = columns.find(|(column, _)| column.field == field)?;
        Some(self.resolve(shape, &row.place.path, depth + 1))
    }

    /// `keyof typeof X`
    fn keys_of(&self, name: &str, path: &FilePath) -> Option<BTreeSet<Literal>> {
        match Self::one(&self.constants, name, path) {
            Some((_, constant)) => object(&constant.value).map(|pairs| {
                pairs
                    .iter()
                    .map(|(key, _)| Literal::Text(key.clone()))
                    .collect()
            }),
            None => Self::one(&self.enums, name, path).map(|(_, members)| {
                members
                    .iter()
                    .map(|(key, _)| Literal::Text(key.clone()))
                    .collect()
            }),
        }
    }

    /// `typeof X[number]`. Without `as const`, X holds any text.
    fn elements_of(&self, name: &str, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        // `typeof statusEnum.enumValues[number]` of Drizzle.
        if let Some(name) = name
            .strip_suffix(".enumValues")
            .or(name.strip_suffix(".options"))
        {
            let (path, constant) = Self::one(&self.constants, name, path)?;
            let is_schema = matches!(constant.value, Value::Schema(_));
            return self
                .list(&constant.value, path, depth + 1)
                .filter(|_| is_schema);
        }
        let (path, constant) = Self::one(&self.constants, name, path)?;
        let list = self.list(&constant.value, path, depth + 1);
        list.filter(|_| constant.is_fixed)
    }

    pub(super) fn literal(&self, value: &Value, path: &FilePath, depth: u8) -> Option<Literal> {
        if depth > 20 {
            return None;
        }
        match value {
            Value::Literal(literal) => Some(literal.clone()),
            Value::Name(name) => {
                let (path, constant) = Self::one(&self.constants, name, path)?;
                self.literal(&constant.value, path, depth + 1)
            }
            Value::Member(name, member) => {
                let find = |pairs: &[(String, Value)], path: &FilePath| {
                    let (_, value) = pairs.iter().find(|(key, _)| key == member)?;
                    self.literal(value, path, depth + 1)
                };
                match Self::one(&self.enums, name, path) {
                    Some((path, members)) => find(members, path),
                    None => {
                        let (path, constant) = Self::one(&self.constants, name, path)?;
                        find(object(&constant.value)?, path)
                    }
                }
            }
            _ => None,
        }
    }

    /// The values of a list, of an object or of an enum.
    pub fn list(&self, value: &Value, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        if depth > 20 {
            return None;
        }
        match value {
            Value::List(items) => {
                let mut all = BTreeSet::new();
                for item in items {
                    match item {
                        Value::Spread(inner) => all.extend(self.list(inner, path, depth + 1)?),
                        item => {
                            all.insert(self.literal(item, path, depth + 1)?);
                        }
                    }
                }
                Some(all)
            }
            Value::Object(pairs) => {
                let values = pairs.iter();
                values
                    .map(|(_, value)| self.literal(value, path, depth + 1))
                    .collect()
            }
            Value::Schema(inner) => self.list(inner, path, depth + 1),
            Value::Name(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) => self.list(&constant.value, path, depth + 1),
                None => {
                    let (path, members) = Self::one(&self.enums, name, path)?;
                    let values = members.iter();
                    values
                        .map(|(_, value)| self.literal(value, path, depth + 1))
                        .collect()
                }
            },
            // `statusEnum.enumValues`
            Value::Member(name, member) if LISTS.contains(&member.as_str()) => {
                self.list(&Value::Name(name.clone()), path, depth + 1)
            }
            _ => None,
        }
    }

    /// Whether null is one of the values. Nothing if a part of the type is not known.
    pub(super) fn takes_null(&self, shape: &Shape, path: &FilePath, depth: u8) -> Option<bool> {
        match shape {
            Shape::Nothing => Some(true),
            Shape::Union(parts) => {
                let mut all = parts.iter().map(|part| self.takes_null(part, path, depth));
                if all.clone().any(|one| one == Some(true)) {
                    return Some(true);
                }
                all.all(|one| one == Some(false)).then_some(false)
            }
            Shape::Name(name) if depth < 20 => match Self::one(&self.types, name, path) {
                Some((path, shape)) => self.takes_null(shape, path, depth + 1),
                None => Self::one(&self.enums, name, path).map(|_| false),
            },
            Shape::Literal(_) | Shape::Plain(_) | Shape::Bool | Shape::Template(_) => Some(false),
            _ => None,
        }
    }
}

fn object(value: &Value) -> Option<&[(String, Value)]> {
    match value {
        Value::Object(pairs) => Some(pairs),
        _ => None,
    }
}
