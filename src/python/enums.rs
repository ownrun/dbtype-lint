//! The members of enums, and the values of `Literal`.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::{Literal, values_of};
use crate::python::Python;
use crate::python::modules::{Module, Owner};
use crate::python::tree::Expr;
use crate::rust::{Definition, Reading, RustType};

/// What the bases of a class make of it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Kind {
    pub(super) is_enum: bool,
    /// Its members are texts: `class Status(str, Enum)`.
    pub(super) is_text: bool,
    /// `auto()` makes the name in small letters.
    is_lower: bool,
    /// `TextChoices` of Django, whose members can have a label: `NEW = "new", "New"`.
    pub(super) is_labeled: bool,
    /// Its own code decides the values.
    is_changed: bool,
}

/// The names and the values of the members.
#[derive(Debug)]
pub(super) struct Members {
    pub(super) names: BTreeSet<Literal>,
    /// Nothing if one of them cannot be read.
    pub(super) values: Option<BTreeSet<Literal>>,
}

pub(super) fn by_name(name: &str) -> String {
    format!("{name} by name")
}

pub(super) fn by_value(name: &str) -> String {
    format!("{name} by value")
}

/// For columns where nothing says which of them the database gets.
pub(super) fn by_any(name: &str) -> String {
    format!("{name} by name or value")
}

pub(super) const fn exact(values: Values) -> Definition {
    Definition::Given(Ok(Reading::exact(values)))
}

impl Python {
    pub(super) fn kind(&self, owner: Owner<'_>, depth: u8) -> Kind {
        let methods = &owner.class.methods;
        let mut kind = Kind {
            is_changed: methods.contains("__new__") || methods.contains("_generate_next_value_"),
            ..Kind::default()
        };
        if depth > 9 {
            return kind;
        }
        for base in self.bases(owner) {
            let own = self.kind(base, depth + 1);
            kind.is_enum |= own.is_enum;
            kind.is_text |= own.is_text;
            kind.is_lower |= own.is_lower;
            kind.is_changed |= own.is_changed;
            kind.is_labeled |= own.is_labeled;
        }
        for base in &owner.class.bases {
            let Expr::Name(name) = base else {
                continue;
            };
            if self.find_in(owner, name).is_some() {
                continue;
            }
            match name.last().map(String::as_str) {
                Some("Enum" | "IntEnum") => kind.is_enum = true,
                Some("StrEnum") => {
                    // The one of the package `strenum` takes the names as they are.
                    let is_lower = ["enum", "backports"].contains(&&*name[0]);
                    kind = Kind {
                        is_enum: true,
                        is_text: true,
                        is_lower,
                        ..kind
                    }
                }
                Some("TextChoices" | "IntegerChoices") if name[0] == "django" => {
                    kind.is_enum = true;
                    kind.is_labeled = true;
                    kind.is_text |= name.last().is_some_and(|last| last == "TextChoices");
                }
                Some("Choices") if name[0] == "django" => {
                    kind.is_enum = true;
                    kind.is_labeled = true;
                }
                Some("str") => kind.is_text = true,
                _ => {}
            }
        }
        kind
    }

    /// The members of an enum. Nothing if the class has none, or code that can add some.
    pub(super) fn members(&self, owner: Owner<'_>, kind: Kind) -> Option<Members> {
        let (mut names, mut values) = (Vec::new(), Vec::new());
        for one in &owner.class.attributes {
            // Python has other plans for `_ignore_` and `__order`. `_1m` is a member.
            let is_other =
                one.name.starts_with("__") || one.name.starts_with('_') && one.name.ends_with('_');
            let Some(value) = one.value.as_ref().filter(|_| !is_other) else {
                continue;
            };
            // `DEFAULT = NEW`
            let is_name = |name: &String| names.contains(&Literal::Text(name.clone()));
            if matches!(value, Expr::Name(path) if path.len() == 1 && is_name(&path[0])) {
                continue;
            }
            let value = match self.follow(owner.module, value, 0).1 {
                Expr::List(all) if kind.is_labeled && all.len() == 2 => {
                    self.follow(owner.module, &all[0], 0).1
                }
                value => value,
            };
            let value = match value {
                // A function is no member.
                Expr::Lambda(_) => continue,
                Expr::Text(text) => Some(Literal::Text(text.clone())),
                Expr::Number(number) => Some(Literal::Number(*number)),
                Expr::Call(call) if call.last() == "auto" && kind.is_lower => {
                    Some(Literal::Text(one.name.to_lowercase()))
                }
                Expr::Call(call) if call.last() == "auto" && kind.is_labeled && kind.is_text => {
                    Some(Literal::Text(one.name.clone()))
                }
                _ => None,
            };
            // The second name of a value is no member of its own.
            if value.is_some() && values.contains(&value) {
                continue;
            }
            names.push(Literal::Text(one.name.clone()));
            values.push(value);
        }
        if names.is_empty() || owner.class.has_more {
            return None;
        }
        let values = values.into_iter().collect::<Option<BTreeSet<_>>>();
        Some(Members {
            names: names.into_iter().collect(),
            values: values.filter(|_| !kind.is_changed),
        })
    }

    /// The types of an enum: what the database gets if it stores the names, or the values, and one
    /// for which nobody says it.
    pub(super) fn enum_types(&self, owner: Owner<'_>, kind: Kind) -> Vec<RustType> {
        let class = owner.class;
        let new = |name: String, definition: Definition| {
            RustType::new(name, class.place.clone(), definition)
        };
        let Some(members) = self.members(owner, kind) else {
            return match class.has_more {
                true => vec![
                    new(by_any(&class.name), Definition::ByHand),
                    new(class.name.clone(), Definition::ByHand),
                ],
                false => Vec::new(),
            };
        };
        let of = |all: &BTreeSet<Literal>| values_of(all);
        let names = of(&members.names).map(|all| new(by_name(&class.name), exact(all)));
        let values = members.values.as_ref().and_then(of);
        let values = values.map(|all| {
            let more = all.clone();
            let definition = match kind.is_labeled {
                true => Definition::Choices { all, more },
                false => exact(all),
            };
            new(by_value(&class.name), definition)
        });
        // Both are the same in `NEW = "NEW"`.
        let ways: BTreeSet<_> = members.values.into_iter().chain([members.names]).collect();
        let ways = || Definition::Ways(ways.iter().filter_map(of).collect());
        let any = [by_any(&class.name), class.name.clone()];
        let any = any.map(|name| new(name, ways()));
        names.into_iter().chain(values).chain(any).collect()
    }

    /// The values of `Literal["a", "b"]`, also with `None` or another `Literal` in it.
    pub(super) fn literals(
        &self,
        module: &Module,
        all: &[Expr],
        depth: u8,
    ) -> Option<BTreeSet<Literal>> {
        let mut found = BTreeSet::new();
        for one in all {
            match self.follow(module, one, 0) {
                (_, Expr::Text(text)) => {
                    found.insert(Literal::Text(text.clone()));
                }
                (_, Expr::Number(number)) => {
                    found.insert(Literal::Number(*number));
                }
                (_, Expr::None) => {}
                (module, Expr::Of(name, inner)) if is_literal(name) && depth < 9 => {
                    found.extend(self.literals(module, inner, depth + 1)?);
                }
                _ => return None,
            }
        }
        Some(found)
    }
}

pub(super) fn is_literal(name: &[String]) -> bool {
    name.last().is_some_and(|last| last == "Literal")
}
