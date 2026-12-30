//! Read the `choices` of a field of Django.

use std::collections::BTreeSet;

use crate::code::Literal;
use crate::python::Python;
use crate::python::columns::{Field, Types};
use crate::python::django::{Kind, option};
use crate::python::enums::by_value;
use crate::python::modules::{Found, Owner};
use crate::python::tree::{Call, Expr};
use crate::rust::Holds;

const CHOICES: &str = "the linter cannot read the `choices` of this field";

/// Whether `[(one, one) for one in STATES]` takes the things as they are, or `one.value`.
fn takes_all(code: &str) -> Option<bool> {
    let (pair, rest) = code
        .strip_prefix('[')?
        .trim_start()
        .strip_prefix('(')?
        .split_once(" for ")?;
    let (name, rest) = rest.split_once(" in ")?;
    let (first, _) = pair.split_once(',')?;
    let is_plain = !rest.contains(" if ") && !name.contains(',');
    match first.trim().strip_prefix(name.trim())? {
        "" if is_plain => Some(true),
        ".value" if is_plain => Some(false),
        _ => None,
    }
}

/// The values as the field stores them: `(1, "One")` in a `CharField` is `1` as a text.
fn stored(all: BTreeSet<Literal>, kind: Kind) -> BTreeSet<Literal> {
    let turned = |one: Literal| match (one, kind) {
        (Literal::Number(number), Kind::Text(_)) => Literal::Text(number.to_string()),
        (Literal::Text(text), Kind::Whole) => match text.parse() {
            Ok(number) => Literal::Number(number),
            Err(_) => Literal::Text(text),
        },
        (one, _) => one,
    };
    all.into_iter().map(turned).collect()
}

impl Python {
    /// The class that `Status`, `Status.choices` or `Status.NEW` is about.
    fn choices_class<'a>(&'a self, owner: Owner<'a>, name: &[String]) -> Option<Owner<'a>> {
        let (first, rest) = name.split_first()?;
        // `Status = OrderStatus` in the class
        let (owner, name) = match option(&owner.class.attributes, first) {
            Some(Expr::Name(other)) if other != name => {
                (owner, other.iter().chain(rest).cloned().collect())
            }
            Some(_) => return None,
            None => (owner, name.to_vec()),
        };
        let inherited = || {
            let (last, outer) = name.split_last()?;
            let line = self.line(self.find_in(owner, outer)?.class()?);
            line.into_iter().find_map(|one| {
                let module = one.module;
                let item = module.items.get(&format!("{}.{last}", one.class.name))?;
                Found { module, item }.class()
            })
        };
        let found = self.find_in(owner, &name).and_then(Found::class);
        let found = found.or_else(inherited);
        found.filter(|one| self.kind(*one, 0).is_enum)
    }

    /// The value of one choice: `"new"`, `NEW`, `Status.NEW` or `Status.NEW.value`.
    fn choice(&self, owner: Owner<'_>, value: &Expr) -> Option<Literal> {
        let short;
        let value = match value {
            Expr::Name(name) if name.last().is_some_and(|last| last == "value") => {
                short = Expr::Name(name[..name.len() - 1].to_vec());
                &short
            }
            value => value,
        };
        match self.constant(owner, value).1 {
            // The member of a `TextChoices` has its label too.
            Expr::List(all) => match &all[..] {
                [value, _] => value.literal(),
                _ => None,
            },
            value => value.literal(),
        }
    }

    /// The values of `[("s", "Small"), ("Large", [("l", "L")])]`. Nothing if one cannot be read.
    fn listed_choices(
        &self,
        owner: Owner<'_>,
        value: &Expr,
        depth: u8,
    ) -> Option<BTreeSet<Literal>> {
        let (owner, value) = self.constant(owner, value);
        let pairs: Vec<_> = match value {
            _ if depth > 3 => return None,
            Expr::List(all) => {
                let pairs = all.iter().map(|one| match self.constant(owner, one).1 {
                    Expr::List(pair) => match &pair[..] {
                        [value, label] => Some((value, label)),
                        _ => None,
                    },
                    _ => None,
                });
                pairs.collect::<Option<_>>()?
            }
            Expr::Each(code, from) => {
                let is_plain = takes_all(code)?;
                if let Some(class) = self.choices_class(owner, from) {
                    let all = self.members(class, self.kind(class, 0))?.values;
                    return all.filter(|_| !is_plain);
                }
                let from = Expr::Name(from.clone());
                let (owner, all) = self.constant(owner, &from);
                return match all {
                    Expr::List(all) if is_plain => {
                        all.iter().map(|one| self.choice(owner, one)).collect()
                    }
                    _ => None,
                };
            }
            Expr::Map(all) => all.iter().map(|(value, label)| (value, label)).collect(),
            _ => return None,
        };
        let mut found = BTreeSet::new();
        for (value, label) in pairs {
            match (value, self.constant(owner, label).1) {
                (_, Expr::List(_) | Expr::Map(_)) => {
                    found.extend(self.listed_choices(owner, label, depth + 1)?);
                }
                // The label of the empty choice.
                (Expr::None, _) => {}
                _ => {
                    found.insert(self.choice(owner, value)?);
                }
            }
        }
        Some(found)
    }

    /// What `choices` leaves for a field. Nothing if it has none.
    pub(super) fn chosen(
        &self,
        owner: Owner<'_>,
        field: &Field<'_>,
        (call, kind): (&Call, Kind),
        types: &mut Types,
    ) -> Option<Holds> {
        let choices = call.named("choices")?;
        // `KINDS = Kind.choices`
        let (from, choices) = self.constant(owner, choices);
        let flag = |name: &str| match call.named(name) {
            None if !call.has_more => Some(false),
            Some(Expr::Flag(flag)) => Some(*flag),
            _ => None,
        };
        let (blank, null) = (flag("blank"), flag("null"));
        // Django stores "" for a text field that nobody fills in. With NULL it can be both.
        let is_empty = blank == Some(true) && null == Some(false);
        let mut more = BTreeSet::new();
        if !is_empty && blank != Some(false) && matches!(kind, Kind::Text(_)) {
            more.insert(Literal::Text(String::new()));
        }
        // Django stores the default without a look at the choices.
        let usual = ["default", "db_default"].map(|name| call.named(name));
        for usual in usual.into_iter().flatten() {
            more.extend(self.choice(owner, usual));
        }
        let more = stored(more, kind);
        let class = match choices {
            Expr::Name(name) => {
                let is_listed = name.last().is_some_and(|last| last == "choices");
                let inner = if is_listed {
                    &name[..name.len() - 1]
                } else {
                    name
                };
                // `Role.choices` of another enum is a method or a list of its own.
                let class = self.choices_class(from, inner);
                class.filter(|class| self.kind(*class, 0).is_labeled && !class.class.has("choices"))
            }
            _ => None,
        };
        let all = match class {
            Some(class) => {
                let members = self.members(class, self.kind(class, 0));
                let values = members.and_then(|all| all.values);
                let is_whole =
                    |all: &BTreeSet<_>| more.is_subset(all) && *all == stored(all.clone(), kind);
                if !is_empty && values.as_ref().is_some_and(is_whole) {
                    let name = by_value(&class.class.name);
                    return Some(Holds::in_file(name, &class.class.place.path));
                }
                values
            }
            None => self.listed_choices(from, choices, 0),
        };
        let Some(all) = all else {
            return Some(Holds::Unclear(CHOICES));
        };
        let mut all = stored(all, kind);
        let is_text = all.iter().all(|one| matches!(one, Literal::Text(_)));
        if all.is_empty() {
            return None;
        }
        if is_empty && is_text {
            all.insert(Literal::Text(String::new()));
        }
        Some(types.declare_choices(field, &all, &more))
    }
}
