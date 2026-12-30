//! Find the columns of a class: its table, its own fields, and those of base and embedded classes.

use std::collections::{BTreeMap, BTreeSet};

use crate::Values;
use crate::java::Java;
use crate::java::model::{Annotation, Class, Member, Shape, Value, basic, by_name, by_number};
use crate::java::tree::is_kotlin;
use crate::rust::{Column, Definition, Holds, RustType};
use crate::stored::{Basic, Native};
use crate::values::amount::Amounts;
use crate::values::rule::Rule;

const UNKNOWN: &str = "the linter does not know the type of this field";
const LIST: &str = "this field holds a list";

/// With these, other code decides what the database gets.
const CONVERTERS: &[&str] = &["Convert", "Type", "JdbcTypeCode", "JdbcType", "JavaType"];

fn named(class: &Class, name: String) -> Holds {
    Holds::Named {
        name,
        package: Some(class.place.path.to_string_lossy().into_owned()),
    }
}

/// The columns that other classes give to fields.
pub(super) type Names = BTreeMap<String, String>;

impl Java {
    /// The names in `@AttributeOverride(name = "city", column = @Column(name = "home_city"))`.
    /// Nothing if one of them cannot be read.
    fn overrides(&self, all: &[Annotation], class: &Class) -> Option<Names> {
        let lists = all.iter().filter(|one| one.name == "AttributeOverrides");
        let lists = lists.flat_map(|one| one.arguments.iter().map(|(_, value)| value));
        let inner = lists.flat_map(|value| match value {
            Value::List(all) => &all[..],
            one => std::slice::from_ref(one),
        });
        let inner = inner.map(|value| match value {
            Value::Annotation(one) => Some(one),
            _ => None,
        });
        let own = all.iter().filter(|one| one.name == "AttributeOverride");
        let all = own.map(Some).chain(inner);
        let names = all.map(|one| {
            let one = one?;
            let field = self.text(one.argument(&["name"])?, class, 0)?;
            let Value::Annotation(column) = one.argument(&["column"])? else {
                return None;
            };
            let name = column.argument(&["name"]);
            let name = name.map(|name| self.text(name, class, 0).ok_or(()));
            Some((field, name.transpose().ok()?))
        });
        let names = names.collect::<Option<Vec<_>>>()?.into_iter();
        Some(
            names
                .filter_map(|(field, name)| Some((field, name?)))
                .collect(),
        )
    }

    /// The columns of a field: one, or those of the class that it embeds.
    pub(super) fn columns(
        &self,
        class: &Class,
        member: &Member,
        names: &Names,
        all: &mut (&mut Vec<Column>, &mut Vec<RustType>),
    ) {
        let is_embeddable = |one: &&Class| one.has(&["Embeddable"]) && !one.has_getters;
        let inner = member.ty.as_ref().filter(|ty| !ty.is_array);
        let inner = inner.and_then(|ty| self.find(&ty.name, class));
        let Some(inner) = inner.filter(is_embeddable) else {
            let Some(mut column) = self.column(class, member, all.1) else {
                return;
            };
            if let Some(name) = names.get(&member.name) {
                column.name.clone_from(name);
                column.is_explicit = true;
                column.native.is_column = true;
            }
            // All columns of an embedded class that is not there are NULL.
            if class.has(&["Embeddable"]) {
                column.native.takes_null = None;
            }
            return all.0.push(column);
        };
        let Some(mut own) = self.overrides(&member.annotations, class) else {
            return;
        };
        let start = format!("{}.", member.name);
        let outer = names.iter().filter_map(|(field, name)| {
            let field = field.strip_prefix(&start)?;
            Some((field.to_owned(), name.clone()))
        });
        own.extend(outer);
        let inner_most = inner.members.iter();
        // A class cannot embed itself.
        inner_most
            .filter(|one| one.ty.as_ref().is_none_or(|ty| ty.last() != class.name))
            .for_each(|one| self.columns(inner, one, &own, all));
    }

    /// The fields that an entity gets from its base classes, with the class of each and the names
    /// that the classes below give them.
    pub(super) fn inherited<'a>(&'a self, class: &'a Class) -> Vec<(&'a Class, &'a Member, Names)> {
        let mut renamed = Names::new();
        let mut names: BTreeSet<_> = class.members.iter().map(|one| &one.name).collect();
        let mut found = Vec::new();
        let mut own = class;
        let is_entity = class.shape == Shape::Class && class.has(&["Entity"]);
        for _ in 0..9 {
            let base = own.extends.as_ref().filter(|_| is_entity);
            let base = base.and_then(|base| self.find(&base.name, own));
            // The fields of another entity can be in its own table.
            let Some(base) = base.filter(|one| !one.has(&["Entity"])) else {
                break;
            };
            let Some(new) = self.overrides(&own.annotations, own) else {
                break;
            };
            for (field, name) in new {
                renamed.entry(field).or_insert(name);
            }
            if base.has(&["MappedSuperclass"]) && !base.has_getters {
                let new = base.members.iter().filter(|one| names.insert(&one.name));
                found.extend(new.map(|one| (base, one, renamed.clone())));
            }
            own = base;
        }
        found
    }

    /// The table that the code names. Nothing if it has the name of the class.
    pub(super) fn table(&self, class: &Class) -> Result<Option<String>, ()> {
        let value = match class.shape {
            Shape::Table => class.base.first().map(|(_, value)| value),
            _ => {
                let of = |name: &str| class.annotations.iter().find(|one| one.name == name);
                let named = class
                    .table()
                    .and_then(|one| one.argument(&["name", "value"]));
                named.or_else(|| of("Entity")?.argument(&["name"]))
            }
        };
        value
            .map(|value| self.text(value, class, 0).ok_or(()))
            .transpose()
    }

    /// A field of a class. Its rules become a type of their own.
    fn column(&self, class: &Class, member: &Member, found: &mut Vec<RustType>) -> Option<Column> {
        const OTHER: &[&str] = &[
            "Transient",
            "OneToMany",
            "ManyToOne",
            "OneToOne",
            "ManyToMany",
            "ManyToAny",
            "Any",
            "ElementCollection",
            "Embedded",
            "EmbeddedId",
            "Formula",
            "JoinColumn",
            "JoinColumns",
            "JoinFormula",
            "MappedCollection",
            "Relation",
        ];
        let of = |names: &[&str]| {
            let mut all = member.annotations.iter();
            all.find(|one| names.contains(&one.name.as_str()))
        };
        let tag = of(&["Column", "TableField", "TableId", "MappedProperty"]);
        let is_elsewhere = tag.is_some_and(|tag| {
            tag.argument(&["table"]).is_some()
                || matches!(tag.argument(&["exist"]), Some(Value::Flag(false)))
        });
        if of(OTHER).is_some() || is_elsewhere {
            return None;
        }
        let explicit = tag.and_then(|tag| tag.argument(&["name", "value"]));
        let explicit = match explicit {
            Some(value) => Some(self.text(value, class, 0)?).filter(|name| !name.is_empty()),
            None => None,
        };
        let is_entity = class.has(&["Entity", "MappedSuperclass", "Embeddable"]);
        let mut ty = member.ty.as_ref();
        if let Some(inner) = ty.filter(|ty| ty.last() == "Optional") {
            ty = inner.arguments.first();
        }
        let base = ty.and_then(basic);
        let is_bool =
            ty.is_some_and(|ty| ["boolean", "Boolean"].contains(&ty.last()) && !ty.is_array);
        let lists = [
            "List",
            "Set",
            "Map",
            "Collection",
            "MutableList",
            "MutableSet",
            "EnumSet",
        ];
        let holds = match (ty, &base) {
            (_, Some(base)) => Holds::Basic(base.clone()),
            _ if is_bool => Holds::Bool,
            (Some(ty), _) if ty.is_array || lists.contains(&ty.last()) => Holds::Unclear(LIST),
            (Some(ty), _) => match self.find(&ty.name, class) {
                Some(found) if found.shape == Shape::Enum && is_entity => {
                    self.enumerated(member, found)
                }
                Some(found) => named(found, found.name.clone()),
                None => Holds::Unclear(UNKNOWN),
            },
            (None, _) => Holds::Unclear(UNKNOWN),
        };
        let mut column = Column {
            field: format!("{}.{}", class.name, member.name),
            is_explicit: explicit.is_some(),
            name: explicit.unwrap_or_else(|| member.name.clone()),
            place: member.place.clone(),
            holds,
            native: Native {
                longest: None,
                is_written: false,
                takes_null: ty
                    .filter(|_| is_entity)
                    .and_then(|ty| ty.takes_null(is_kotlin(&class.place.path))),
                basic: match (&base, is_bool) {
                    (Some(base), _) => Some(Basic::of(base)),
                    (_, true) => Some(Basic::Bool),
                    _ => None,
                },
                is_column: tag.is_some_and(|tag| tag.argument(&["name", "value"]).is_some()),
            },
        };
        // A converter can write a text as something else.
        let is_converted = |one: &Annotation| CONVERTERS.contains(&one.name.as_str());
        if member.annotations.iter().any(is_converted)
            && !matches!(column.holds, Holds::Named { .. })
        {
            column.holds = Holds::Unclear("a converter writes the values of this field");
            column.native.basic = None;
        }
        if is_entity {
            self.add_rules(class, member, &mut column, found);
        }
        Some(column)
    }

    /// Hibernate checks the rules of a field before it stores a row.
    fn add_rules(
        &self,
        class: &Class,
        member: &Member,
        column: &mut Column,
        found: &mut Vec<RustType>,
    ) {
        if let Holds::Basic(base) = &column.holds
            && let Some(reading) = self.rules(class, member, base)
        {
            let place = member.place.clone();
            let ty = RustType::new(column.field.clone(), place, Definition::Given(reading));
            // Several entities can have the same base class.
            if !found
                .iter()
                .any(|one| one.name == ty.name && one.place == ty.place)
            {
                found.push(ty);
            }
            column.holds = named(class, column.field.clone());
        }
    }

    /// How JPA stores the enum in this field.
    fn enumerated(&self, member: &Member, found: &Class) -> Holds {
        let of = |name: &str| member.annotations.iter().find(|one| one.name == name);
        let is_converted = CONVERTERS.iter().any(|name| of(name).is_some());
        // `@Converter(autoApply = true)` and `@EnumeratedValue` say it in another place.
        let is_automatic = self.classes.iter().any(|one| {
            let mut all = one.annotations.iter();
            all.any(|one| {
                matches!(one.argument(&["autoApply"]), Some(Value::Flag(true)))
                    || one.argument(&["defaultForType"]).is_some()
            })
        });
        let mut members = found.members.iter().flat_map(|one| &one.annotations);
        if is_converted || is_automatic || members.any(|one| one.name == "EnumeratedValue") {
            return named(found, found.name.clone());
        }
        let way = of("Enumerated").and_then(|one| one.argument(&["value"]));
        match way {
            None => named(found, by_number(found)),
            Some(Value::Name(path)) => match path.last().map(String::as_str) {
                Some("STRING") => named(found, by_name(found)),
                Some("ORDINAL") => named(found, by_number(found)),
                _ => Holds::Unclear(UNKNOWN),
            },
            Some(_) => Holds::Unclear(UNKNOWN),
        }
    }

    /// `val status = enumerationByName("status", 10, Status::class)`
    pub(super) fn exposed(&self, class: &Class, member: &Member) -> Option<Column> {
        let call = member.call.as_ref()?;
        let name = self.text(&call.arguments.first()?.1, class, 0)?;
        let whole = |bits: u32| {
            let most = 1_i128 << (bits - 1);
            Some(Values::Number(Amounts::new([(-most, most - 1)])))
        };
        let base = match call.name.as_str() {
            "varchar" | "char" | "text" | "mediumText" | "largeText" => {
                Some(Values::Text(Rule::any()))
            }
            "byte" => whole(8),
            "short" => whole(16),
            "integer" => whole(32),
            "long" => whole(64),
            _ => None,
        };
        let known = [
            "bool",
            "enumeration",
            "enumerationByName",
            "customEnumeration",
            "reference",
            "optReference",
            "uuid",
            "decimal",
            "float",
            "double",
            "binary",
            "blob",
            "date",
            "datetime",
            "time",
            "timestamp",
            "timestampWithTimeZone",
            "duration",
            "json",
            "jsonb",
        ];
        let of_enum = || {
            let class_of = call.arguments.iter().find_map(|(_, value)| match value {
                Value::Name(path) => path.strip_suffix(&["class".to_owned()]),
                _ => None,
            });
            let name = call.of.as_ref().map(|ty| &ty.name[..]).or(class_of)?;
            self.find(name, class)
                .filter(|one| one.shape == Shape::Enum)
        };
        let is_changed = call.then.iter().any(|one| one == "transform");
        let holds = match (call.name.as_str(), &base) {
            _ if is_changed => Holds::Unclear("a function changes the values of this field"),
            (_, Some(base)) => Holds::Basic(base.clone()),
            ("bool", _) => Holds::Bool,
            (way @ ("enumeration" | "enumerationByName"), _) => match of_enum() {
                Some(found) if way == "enumeration" => named(found, by_number(found)),
                Some(found) => named(found, by_name(found)),
                None => Holds::Unclear(UNKNOWN),
            },
            _ => Holds::Unclear(UNKNOWN),
        };
        let is_nullable =
            call.name == "optReference" || call.then.iter().any(|one| one == "nullable");
        Some(Column {
            field: format!("{}.{}", class.name, member.name),
            name,
            is_explicit: true,
            place: member.place.clone(),
            holds,
            native: Native {
                longest: None,
                is_written: false,
                takes_null: is_nullable.then_some(true),
                basic: match call.name.as_str() {
                    "bool" => Some(Basic::Bool),
                    _ => base.as_ref().map(Basic::of),
                }
                .filter(|_| !is_changed),
                is_column: base.is_some() || known.contains(&call.name.as_str()),
            },
        })
    }
}
