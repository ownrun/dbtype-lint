//! Find the tables of Django: its models, with the fields that they get from abstract bases.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::Literal;
use crate::python::Python;
use crate::python::columns::{Field, Types, basic, named, whole};
use crate::python::enums::by_value;
use crate::python::modules::{Found, Module, Owner};
use crate::python::tree::{Attribute, Call, Class, Expr, Item};
use crate::rust::{Column, Definition, Holds, RustType};
use crate::stored::{Basic, Native};
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

const CHOICES: &str = "the linter cannot read the `choices` of this field";
const UNKNOWN: &str = "the linter does not know the values of this field";

/// What a field is in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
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

fn option<'a>(all: &'a [Attribute], name: &str) -> Option<&'a Expr> {
    all.iter().find(|one| one.name == name)?.value.as_ref()
}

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
            let is_own = match self
                .find_in(owner, &call.name)
                .map(|found| (found.module, found.item))
            {
                Some((module, Item::Class(class))) => self.is_field(Owner { module, class }),
                Some(_) => false,
                None => is_field || last.ends_with("ForeignKey"),
            };
            return is_own.then_some((Kind::Own, None));
        }
        let length = match (kind, call.named("max_length")) {
            (Kind::Text(_), Some(length)) => match self.constant(owner, length) {
                (_, Expr::Number(length)) => usize::try_from(*length).ok(),
                _ => None,
            },
            (Kind::Text(usual), None) => usual,
            _ => None,
        };
        is_field.then_some((kind, length))
    }

    /// Whether nobody can read what a call gives, such as `key = make_key()`.
    fn makes_any(&self, owner: Owner<'_>, call: &Call) -> bool {
        let found = self.find_in(owner, &call.name).map(|found| found.item);
        !matches!(found, Some(Item::Class(_)))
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
        match owner
            .module
            .items
            .get(&format!("{}.Meta", owner.class.name))?
        {
            Item::Class(class) => Some(Owner {
                module: owner.module,
                class,
            }),
            _ => None,
        }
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
    fn constant<'a>(&'a self, owner: Owner<'a>, value: &'a Expr) -> (Owner<'a>, &'a Expr) {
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
            && let Some(found) = self.find_in(owner, outer)
            && let Item::Class(class) = found.item
        {
            let inner = Owner {
                module: found.module,
                class,
            };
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
        let class_of = |found: Found<'a>| match found.item {
            Item::Class(class) => Some(Owner {
                module: found.module,
                class,
            }),
            _ => None,
        };
        let inherited = || {
            let (last, outer) = name.split_last()?;
            let line = self.line(class_of(self.find_in(owner, outer)?)?);
            line.into_iter().find_map(|one| {
                let item = one
                    .module
                    .items
                    .get(&format!("{}.{last}", one.class.name))?;
                let module = one.module;
                class_of(Found { module, item })
            })
        };
        let found = self.find_in(owner, &name).and_then(class_of);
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
            Expr::Text(text) => Some(Literal::Text(text.clone())),
            Expr::Number(number) => Some(Literal::Number(*number)),
            // The member of a `TextChoices` has its label too.
            Expr::List(all) => match &all[..] {
                [Expr::Text(text), _] => Some(Literal::Text(text.clone())),
                [Expr::Number(number), _] => Some(Literal::Number(*number)),
                _ => None,
            },
            _ => None,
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
    fn chosen(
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
                    return Some(named(name, &class.class.place.path));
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
    pub(super) fn django_model(&self, owner: Owner<'_>, types: &mut Types) -> Option<RustType> {
        let class = owner.class;
        let is_proxy = || matches!(self.option(owner, "proxy"), Some((_, Expr::Flag(true))));
        let is_unsure = |one: Owner<'_>| one.module.unsure.contains(&one.class.name);
        if is_unsure(owner) || !self.is_model(owner) || self.is_abstract_model(owner) || is_proxy()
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
                || is_unsure(*one);
            let is_known = |base: &Expr| match base {
                Expr::Name(name) | Expr::Of(name, _) => {
                    let last = name.last().map_or("", String::as_str);
                    let found = self.find_in(*one, name);
                    match found.map(|found| (found.module, found.item)) {
                        Some((module, Item::Class(class))) => {
                            !std::ptr::eq(class, one.class) && !module.unsure.contains(&class.name)
                        }
                        Some(_) => false,
                        // Others in Django, such as `Group`, have a key.
                        None => {
                            last == "object" || last != "AbstractBaseSession" && is_model_base(name)
                        }
                    }
                }
                _ => false,
            };
            has_key |= one.class.has_more || !one.class.bases.iter().all(is_known);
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
                    let key = call.named("primary_key");
                    has_key |= key.is_some()
                        || call.has_more
                        || call.last() == "CompositePrimaryKey"
                        || attribute.name == "id";
                    let kind = self.field_kind(*one, value).map(|(kind, _)| kind);
                    has_key |= kind == Some(Kind::Own)
                        || kind.is_some_and(|kind| has_name(call, kind))
                        || kind.is_none() && !is_django(&call.name) && self.makes_any(*one, call);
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
        let mut row = RustType::new(
            class.name.clone(),
            class.place.clone(),
            Definition::row(Some(table), columns),
        );
        row.is_alone = true;
        Some(row)
    }
}
