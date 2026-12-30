//! Find the tables of Django: its models, with the fields that they get from abstract bases.

use std::collections::BTreeSet;

use crate::Values;
use crate::python::Python;
use crate::python::columns::{Field, Types, basic, whole};
use crate::python::modules::{Found, Module, Owner};
use crate::python::tree::{Attribute, Call, Class, Expr, Item};
use crate::rust::{Column, Holds, RustType};
use crate::stored::{Basic, Native};
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

const UNKNOWN: &str = "the linter does not know the values of this field";

/// What a field is in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// With the length that Django takes if the code names none.
    Text(Option<usize>),
    Whole,
    /// Django gives its column a `CHECK (x >= 0)`, which is less than its `choices` say.
    Positive,
    Bool,
    Bytes,
    /// Its column has the name of the field and `_id`.
    Key,
    Other,
    /// A field of the project or of another package, which can do anything.
    Own,
}

/// Whether this is the name of something in Django, and not of a form.
fn is_django(name: &[String]) -> bool {
    name.first().is_some_and(|first| first == "django") && name.iter().all(|one| one != "forms")
}

fn is_model_base(name: &[String]) -> bool {
    const KNOWN: &[&str] = &[
        "Model",
        "AbstractUser",
        "AbstractBaseUser",
        "PermissionsMixin",
        "AbstractBaseSession",
    ];
    is_django(name) && name.last().is_some_and(|last| KNOWN.contains(&&**last))
}

/// Whether this can be the name of something by its place: `CharField("Label", "column")`.
fn has_name(call: &Call, kind: Kind) -> bool {
    call.named("name").is_some() || kind != Kind::Key && call.placed().nth(1).is_some()
}

/// The name of a class without the ones around it.
fn last(class: &Class) -> &str {
    class.name.rsplit('.').next().unwrap_or(&class.name)
}

pub(super) fn option<'a>(all: &'a [Attribute], name: &str) -> Option<&'a Expr> {
    all.iter().find(|one| one.name == name)?.value.as_ref()
}

/// The classes that say the label of an app. They can be in another file than `apps.py`.
fn configs(module: &Module) -> Vec<&Class> {
    let is_config = |base: &Expr| matches!(base, Expr::Name(name) if name.last().is_some_and(|last| last == "AppConfig"));
    let all = module.items.values().filter_map(|item| match item {
        Item::Class(class) => Some(class),
        _ => None,
    });
    all.filter(|class| module.is_apps() || class.bases.iter().any(is_config))
        .collect()
}

impl Python {
    /// The kind of field that an attribute makes. Nothing if it is no column.
    fn field_kind(&self, owner: Owner<'_>, value: &Expr) -> Option<(Kind, Option<usize>)> {
        let Expr::Call(call) = value else {
            return None;
        };
        let last = call.last();
        if last.contains("ManyToMany")
            || last.starts_with("Generic") && last != "GenericIPAddressField"
        {
            return None;
        }
        let kind = match last {
            "CharField" | "CICharField" => Kind::Text(None),
            "TextField" | "CITextField" => {
                return is_django(&call.name).then_some((Kind::Text(None), None));
            }
            "EmailField" | "CIEmailField" => Kind::Text(Some(254)),
            "URLField" => Kind::Text(Some(200)),
            "SlugField" => Kind::Text(Some(50)),
            "FileField" | "ImageField" | "FilePathField" => Kind::Text(Some(100)),
            "IntegerField" | "BigIntegerField" | "SmallIntegerField" | "AutoField"
            | "BigAutoField" | "SmallAutoField" => Kind::Whole,
            "PositiveIntegerField" | "PositiveBigIntegerField" | "PositiveSmallIntegerField" => {
                Kind::Positive
            }
            "BooleanField" | "NullBooleanField" => Kind::Bool,
            "BinaryField" => Kind::Bytes,
            "ForeignKey" | "OneToOneField" => Kind::Key,
            _ => Kind::Other,
        };
        let is_field = last.ends_with("Field") || kind == Kind::Key;
        if !is_django(&call.name) {
            let is_own = match self.find_in(owner, &call.name) {
                Some(found) => found.class().is_some_and(|class| self.is_field(class)),
                None => is_field || last.ends_with("ForeignKey"),
            };
            return is_own.then_some((Kind::Own, None));
        }
        let length = match (kind, call.named("max_length")) {
            (Kind::Text(_), Some(length)) => self.constant(owner, length).1.length(),
            (Kind::Text(usual), None) => usual,
            _ => None,
        };
        is_field.then_some((kind, length))
    }

    /// Whether nobody can read what a call gives, such as `key = make_key()`.
    fn makes_any(&self, owner: Owner<'_>, call: &Call) -> bool {
        let found = self.find_in(owner, &call.name);
        found.and_then(Found::class).is_none()
    }

    /// Whether a class of the project is a field, such as `class Lower(models.CharField)`.
    fn is_field(&self, owner: Owner<'_>) -> bool {
        self.line(owner)
            .iter()
            .flat_map(|one| &one.class.bases)
            .any(|base| {
                matches!(base, Expr::Name(name) if name.last().is_some_and(|last| {
                    last.ends_with("Field") || last.ends_with("ForeignKey")
                }))
            })
    }

    /// Whether Django makes a table for a class, or takes its fields for the tables of others.
    fn is_model(&self, owner: Owner<'_>) -> bool {
        self.line(owner).into_iter().any(|one| {
            let has_field = || {
                let mut all = one.class.attributes.iter().filter_map(|one| one.value.as_ref());
                all.any(|value| matches!(value, Expr::Call(call) if is_django(&call.name) && self.field_kind(one, value).is_some()))
            };
            one.class.bases.iter().any(|base| match base {
                Expr::Name(name) if is_model_base(name) => true,
                // Such as `MPTTModel`, which is a model too if the class has fields.
                Expr::Name(name) | Expr::Of(name, _) => {
                    !is_django(name) && self.find_in(one, name).is_none() && name.last().is_some_and(|last| last != "object") && has_field()
                }
                _ => false,
            })
        })
    }

    /// The class `Meta` in a model.
    fn own_meta<'a>(&'a self, owner: Owner<'a>) -> Option<Owner<'a>> {
        let module = owner.module;
        let item = module.items.get(&format!("{}.Meta", owner.class.name))?;
        Found { module, item }.class()
    }

    /// No `Meta` below it takes this over.
    fn is_abstract_model(&self, owner: Owner<'_>) -> bool {
        let meta = self.own_meta(owner);
        meta.is_some_and(|meta| {
            matches!(
                option(&meta.class.attributes, "abstract"),
                Some(Expr::Flag(true))
            )
        })
    }

    /// An option of the model, by its own `Meta`, or by the one of its first abstract base with one.
    fn option<'a>(&'a self, owner: Owner<'a>, name: &str) -> Option<(Owner<'a>, &'a Expr)> {
        let meta = self.own_meta(owner).or_else(|| {
            let line = self.line(owner).into_iter().skip(1);
            let mut line = line.filter(|one| self.is_abstract_model(*one) || !self.is_model(*one));
            line.find_map(|one| self.own_meta(one))
        })?;
        let mut line = self.line(meta).into_iter();
        line.find_map(|one| Some((one, option(&one.class.attributes, name)?)))
    }

    /// The label of the app that a file is in: the one of its `AppConfig`, or the name of its folder.
    fn app(&self, module: &Module) -> Option<String> {
        let models = module.parts.iter().rposition(|part| part == "models");
        let folder = models
            .filter(|at| *at > 0)
            .and_then(|at| module.parts.get(..at));
        let above = self.modules.iter();
        let above = above.filter(|one| {
            module.parts.starts_with(one.folder()) && (one.is_apps() || !configs(one).is_empty())
        });
        let above: Vec<_> = above.collect();
        let Some(outer) = above
            .iter()
            .map(|one| one.folder())
            .max_by_key(|one| one.len())
        else {
            return folder?.last().cloned();
        };
        // This can be an app without a config, or a part of the one around it.
        if folder.is_some_and(|folder| folder.len() > outer.len()) {
            return None;
        }
        let inner = above.iter().filter(|one| one.folder() == outer);
        let configs =
            inner.flat_map(|config| configs(config).into_iter().map(move |one| (*config, one)));
        let labels = configs.filter_map(|(config, class)| {
            let own = |name: &str| {
                option(&class.attributes, name).map(|one| self.follow(config, one, 0).1.clone())
            };
            match (own("label"), own("name")) {
                (Some(Expr::Text(label)), _) => Some(Some(label)),
                (None, Some(Expr::Text(name))) => Some(name.rsplit('.').next().map(str::to_owned)),
                (None, None) => None,
                _ => Some(None),
            }
        });
        let labels: BTreeSet<_> = labels.collect();
        match labels.len() {
            0 => outer.last().cloned(),
            1 => labels.into_iter().next().flatten(),
            _ => None,
        }
    }

    /// The table of a model that has one of its own.
    fn model_table(&self, owner: Owner<'_>) -> Option<String> {
        if let Some((from, name)) = self.option(owner, "db_table") {
            return match self.constant(from, name).1 {
                // `app"."orders` is a trick to name a schema.
                Expr::Text(name) => Some(name.replace(['"', '`'], "")),
                _ => None,
            };
        }
        let label = match self.option(owner, "app_label") {
            Some((from, label)) => match self.constant(from, label).1 {
                Expr::Text(label) => label.clone(),
                _ => return None,
            },
            None => self.app(owner.module)?,
        };
        let name = format!("{label}_{}", last(owner.class).to_lowercase());
        // Django makes a longer name shorter, with a hash.
        (name.len() <= 63).then_some(name)
    }

    /// What a name stands for, also in a class: `Order.SIZES`.
    pub(super) fn constant<'a>(
        &'a self,
        owner: Owner<'a>,
        value: &'a Expr,
    ) -> (Owner<'a>, &'a Expr) {
        self.constant_in(owner, value, 0)
    }

    fn constant_in<'a>(
        &'a self,
        owner: Owner<'a>,
        value: &'a Expr,
        depth: u8,
    ) -> (Owner<'a>, &'a Expr) {
        // The names of the class come before those of the file.
        if let Expr::Name(name) = value
            && let [name] = &name[..]
            && depth < 9
            && let Some(inner) = option(&owner.class.attributes, name)
            && !matches!(inner, Expr::Call(_))
        {
            return self.constant_in(owner, inner, depth + 1);
        }
        let (module, inner) = self.follow(owner.module, value, 0);
        // The code at the top of a file does not see the names of the class.
        let owner = match std::ptr::eq(inner, value) {
            true => owner,
            false => Owner {
                module,
                class: &module.top,
            },
        };
        let value = inner;
        let Expr::Name(name) = value else {
            return (owner, value);
        };
        if depth < 9
            && let Some((one, outer)) = name.split_last()
            && let Some(inner) = self.find_in(owner, outer).and_then(Found::class)
        {
            let line = self.line(inner);
            let mut line = line
                .iter()
                .filter_map(|from| Some((*from, option(&from.class.attributes, one)?)));
            if let Some((from, value)) = line.next() {
                return self.constant_in(from, value, depth + 1);
            }
        }
        (owner, value)
    }

    fn django_column(
        &self,
        model: &Class,
        owner: Owner<'_>,
        one: &Attribute,
        types: &mut Types,
    ) -> Option<Column> {
        let value = one.value.as_ref()?;
        let (kind, longest) = self.field_kind(owner, value)?;
        let Expr::Call(call) = value else {
            return None;
        };
        if has_name(call, kind) {
            return None;
        }
        let name = match call.named("db_column") {
            None | Some(Expr::None) if kind == Kind::Key => format!("{}_id", one.name),
            // A field of another package can add `_id` or anything else.
            None | Some(Expr::None) if kind == Kind::Own && call.last().ends_with("Key") => {
                return None;
            }
            None | Some(Expr::None) => one.name.clone(),
            Some(name) => match self.constant(owner, name).1 {
                Expr::Text(name) => name.replace(['"', '`'], ""),
                _ => return None,
            },
        };
        let field = Field {
            module: owner.module,
            label: format!("{}.{}", model.name, one.name),
            name: None,
            place: one.place.clone(),
            ty: None,
            call: None,
            is_certain: true,
        };
        let (holds, basic) = match kind {
            Kind::Text(_) => basic(Values::Text(Rule::any())),
            Kind::Whole | Kind::Positive => whole(),
            Kind::Bool => (Holds::Bool, Some(Basic::Bool)),
            Kind::Bytes => basic(Values::Bytes(Bytes::any())),
            Kind::Key | Kind::Other | Kind::Own => (Holds::Unclear(UNKNOWN), None),
        };
        let chosen = matches!(kind, Kind::Text(_) | Kind::Whole)
            .then(|| self.chosen(owner, &field, (call, kind), types));
        let has_more = call.has_more || kind == Kind::Own;
        let takes_null = match (call.named("null"), call.named("primary_key")) {
            (Some(Expr::Flag(null)), None) => Some(*null),
            (None, None)
                if !has_more
                    && call.last() != "NullBooleanField"
                    && call.last() != "GeneratedField" =>
            {
                Some(false)
            }
            (None, Some(Expr::Flag(true))) => Some(false),
            _ => None,
        };
        Some(Column {
            field: field.label,
            name,
            is_explicit: true,
            place: field.place,
            holds: chosen.flatten().unwrap_or(holds),
            native: Native {
                takes_null,
                basic,
                is_column: !has_more,
                is_written: false,
                longest,
            },
        })
    }

    /// The columns of a class that Django has a table for.
    /// Whether a base that nobody can read here can bring a key.
    fn has_unread_base(&self, owner: Owner<'_>) -> bool {
        let is_known = |base: &Expr| match base {
            Expr::Name(name) | Expr::Of(name, _) => {
                let last = name.last().map_or("", String::as_str);
                match self.find_in(owner, name) {
                    Some(found) => found.class().is_some_and(|base| {
                        !std::ptr::eq(base.class, owner.class) && !base.is_unsure()
                    }),
                    // Others in Django, such as `Group`, have a key.
                    None => {
                        last == "object" || last != "AbstractBaseSession" && is_model_base(name)
                    }
                }
            }
            _ => false,
        };
        owner.class.has_more || !owner.class.bases.iter().all(is_known)
    }

    /// Whether a field is the key of its table, or something that can be one.
    fn may_be_key(&self, owner: Owner<'_>, value: &Expr, call: &Call) -> bool {
        if call.named("primary_key").is_some()
            || call.has_more
            || call.last() == "CompositePrimaryKey"
        {
            return true;
        }
        match self.field_kind(owner, value) {
            Some((kind, _)) => kind == Kind::Own || has_name(call, kind),
            None => !is_django(&call.name) && self.makes_any(owner, call),
        }
    }

    pub(super) fn django_model(&self, owner: Owner<'_>, types: &mut Types) -> Option<RustType> {
        let class = owner.class;
        let is_proxy = || matches!(self.option(owner, "proxy"), Some((_, Expr::Flag(true))));
        if owner.is_unsure() || !self.is_model(owner) || self.is_abstract_model(owner) || is_proxy()
        {
            return None;
        }
        let table = self.model_table(owner)?;
        let line = self.line(owner);
        // The table of a base has the fields of all bases of that one too.
        let above = line
            .iter()
            .skip(1)
            .filter(|one| self.is_model(**one) && !self.is_abstract_model(**one));
        let above: BTreeSet<_> = above
            .flat_map(|one| self.line(*one))
            .map(|one| std::ptr::from_ref(one.class))
            .collect();
        let (mut seen, mut columns) = (BTreeSet::new(), Vec::new());
        // Django adds `id` to a model without a key.
        let mut has_key = !above.is_empty();
        // Django takes a field from the first base, with all that this one inherits. Python has
        // another order if two bases have the same base.
        let is_forked = line.iter().any(|one| self.bases(*one).nth(1).is_some());
        let count = |name: &str| {
            let has = |one: &&Owner<'_>| one.class.attributes.iter().any(|one| one.name == name);
            line.iter().skip(1).filter(has).count()
        };
        for one in &line {
            let is_left_out = above.contains(&std::ptr::from_ref(one.class))
                || !self.is_model(*one)
                || one.is_unsure();
            has_key |= self.has_unread_base(*one);
            seen.extend(one.class.changed.iter().map(String::as_str));
            for attribute in &one.class.attributes {
                // Without a value, it only is for tools that check types.
                let Some(value) = &attribute.value else {
                    continue;
                };
                if !seen.insert(attribute.name.as_str()) || is_left_out {
                    continue;
                }
                if let Expr::Call(call) = value {
                    has_key |= attribute.name == "id" || self.may_be_key(*one, value, call);
                }
                if is_forked && !std::ptr::eq(one.class, class) && count(&attribute.name) > 1 {
                    continue;
                }
                columns.extend(self.django_column(class, *one, attribute, types));
            }
            seen.extend(one.class.methods.iter().map(String::as_str));
        }
        if columns.is_empty() {
            return None;
        }
        if !has_key {
            columns.push(Column {
                field: format!("{}.id", class.name),
                name: "id".to_owned(),
                is_explicit: true,
                place: class.place.clone(),
                holds: Holds::Unclear(UNKNOWN),
                native: Native {
                    is_column: true,
                    ..Native::default()
                },
            });
        }
        let mut row = RustType::row(
            class.name.clone(),
            class.place.clone(),
            Some(table),
            columns,
        );
        row.is_alone = true;
        Some(row)
    }
}
