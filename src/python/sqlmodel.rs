//! Find the tables of SQLModel: the classes with `table=True`.

use std::collections::BTreeMap;

use crate::python::Python;
use crate::python::columns::{Field, Types, unread};

use crate::python::modules::{Module, Owner};
use crate::python::tables::column_call;
use crate::python::tree::{Attribute, Call, Expr, Item};
use crate::report::Place;
use crate::rust::{Column, Definition, RustType};
use crate::stored::Basic;

/// What an annotation says besides the type.
struct Noted<'a> {
    takes_null: Option<bool>,
    /// Each `Field(...)` in `Annotated[str, Field(max_length=8)]`, and the file that it is in.
    fields: Vec<(&'a Module, &'a Call)>,
    /// A function gives something there, which can be a `Field` too.
    has_more: bool,
}

type Fields<'a> = BTreeMap<&'a str, (Owner<'a>, &'a Attribute)>;

fn is(name: &[String], wanted: &str) -> bool {
    name.last().is_some_and(|last| last == wanted)
}

/// Whether an attribute belongs to the class, and is no column: `ClassVar[str]`, or `Final` with a value.
fn is_of_class(ty: &Expr, value: Option<&Expr>) -> bool {
    let has_value = value.is_some_and(|value| !matches!(value, Expr::Call(_)));
    matches!(ty, Expr::Name(name) | Expr::Of(name, _)
        if is(name, "ClassVar") || is(name, "Final") && has_value)
}

/// Whether the code says `default=None`, also at the first place.
fn has_none(call: &Call) -> bool {
    let default = call.named("default").or_else(|| call.placed().next());
    matches!(default, Some(Expr::None))
}

impl Python {
    /// The columns of a class with `table=True`.
    pub(super) fn sqlmodel(&self, owner: Owner<'_>, types: &mut Types) -> Option<RustType> {
        let class = owner.class;
        let line = self.line(owner);
        // Below a class with a table, SQLModel makes no other one.
        if line.iter().skip(1).any(|one| one.class.is_table) {
            return None;
        }
        // Of two classes in `if` and `else`, nobody knows which one counts.
        let is_unsure = |one: &Owner<'_>| one.module.unsure.contains(&one.class.name);
        if line.iter().any(is_unsure) {
            return None;
        }
        let table = self.sqlmodel_table(owner, &line)?;
        let table = table.map(|name| self.in_schema(owner, name, true));
        let fields = self.fields(owner, 0).into_values();
        let columns = fields
            .filter_map(|(one, field)| self.sqlmodel_column(one, field, table.is_some(), types));
        let columns: Vec<_> = columns.collect();
        let place = class.place.clone();
        (!columns.is_empty())
            .then(|| RustType::new(class.name.clone(), place, Definition::row(table, columns)))
    }

    /// The fields of a class. The first base wins with all that it has, also from its own bases.
    // shortcut: if a class that is no model gives a field a value, it counts before the one of a model. No
    // project seen does that. Leave such a field out when one does.
    fn fields<'a>(&'a self, owner: Owner<'a>, depth: u8) -> Fields<'a> {
        let is_model = |one: &Owner<'_>| {
            let line = self.line(*one).into_iter();
            let mut bases = line.flat_map(|one| &one.class.bases);
            bases.any(|base| {
                matches!(base, Expr::Name(name) if is(name, "SQLModel") || is(name, "BaseModel"))
            })
        };
        let own = |owner: Owner<'a>| {
            let all = owner.class.attributes.iter();
            all.map(move |one| (one.name.as_str(), (owner, one)))
        };
        let mut found = Fields::new();
        let mixins = self.line(owner).into_iter().skip(1).rev();
        found.extend(mixins.filter(|one| !is_model(one)).flat_map(own));
        let models: Vec<_> = self.bases(owner).filter(is_model).collect();
        for base in models.into_iter().rev().filter(|_| depth < 9) {
            found.extend(self.fields(base, depth + 1));
        }
        found.extend(own(owner));
        found
    }

    /// The name of the table. An inner nothing means that only the name of the class is known, and an
    /// outer one that it could be any.
    fn sqlmodel_table(&self, owner: Owner<'_>, line: &[Owner<'_>]) -> Option<Option<String>> {
        let class = &owner.class.name;
        let class = class.rsplit('.').next().unwrap_or(class).to_lowercase();
        let named = line.iter().find_map(|one| {
            let mut all = one.class.attributes.iter();
            let named = all.find(|one| one.name == "__tablename__")?;
            Some((one.module, named, named.value.as_ref()?))
        });
        if let Some((module, named, value)) = named {
            return match self.follow(module, value, 0).1 {
                Expr::Text(name) => Some(Some(name.clone())),
                Expr::Call(call) if call.name[..] == ["cls", "__name__", "lower"] => {
                    Some(Some(class))
                }
                _ => named.is_declared.then_some(None),
            };
        }
        // A base of another package can name the table.
        let is_known = |one: &Owner<'_>, base: &Expr| match base {
            Expr::Name(name) | Expr::Of(name, _) => {
                const KNOWN: &[&str] = &["SQLModel", "BaseModel", "Generic", "ABC", "object"];
                KNOWN.iter().any(|known| is(name, known)) || self.find_in(*one, name).is_some()
            }
            _ => false,
        };
        let mut bases = line
            .iter()
            .flat_map(|one| one.class.bases.iter().map(move |base| (one, base)));
        Some(
            bases
                .all(|(one, base)| is_known(one, base))
                .then_some(class),
        )
    }

    fn sqlmodel_column(
        &self,
        owner: Owner<'_>,
        attribute: &Attribute,
        is_certain: bool,
        types: &mut Types,
    ) -> Option<Column> {
        let value = attribute.value.as_ref();
        let ty = attribute.ty.as_ref();
        let ty = ty.filter(|ty| !is_of_class(ty, value))?;
        // Pydantic keeps `_name` to the class.
        if attribute.name.starts_with('_') || attribute.name == "model_config" {
            return None;
        }
        let module = owner.module;
        let mut noted = self.noted(module, ty, 0);
        let mut call = Call {
            name: vec!["sqlalchemy".to_owned(), "mapped_column".to_owned()],
            arguments: Vec::new(),
            spread: None,
            has_more: noted.has_more || noted.fields.len() > 1,
            place: attribute.place.clone(),
        };
        let (from, value) = value.map_or((module, None), |value| {
            let (from, value) = self.follow(module, value, 0);
            (from, Some(value))
        });
        let mut own = None;
        match value {
            Some(Expr::Call(field)) if is(&field.name, "Relationship") => return None,
            Some(Expr::Call(field)) if self.is_field_call(from, field) => {
                own = Some(field);
                noted.fields.insert(0, (from, field));
            }
            // A function can give a whole `Field`.
            Some(Expr::Call(_) | Expr::Of(..) | Expr::Other) => call.has_more = true,
            Some(Expr::Name(name)) => {
                // `Status.NEW`
                let class = name
                    .split_last()
                    .map(|(_, class)| Expr::Name(class.to_vec()));
                call.has_more |= class.and_then(|one| self.enum_of(from, &one)).is_none();
            }
            _ => {}
        }
        let mut field = Field {
            module,
            label: format!("{}.{}", owner.class.name, attribute.name),
            name: Some(&attribute.name),
            place: attribute.place.clone(),
            ty: Some(ty),
            call: None,
            is_certain,
        };
        // The names in a `Field` of another file mean something there. And versions of SQLModel differ in
        // what they take from one in `Annotated`.
        let is_hidden = |(from, one): &(&Module, &Call)| {
            let is_own = own.is_some_and(|own| std::ptr::eq(own, *one));
            let is_here = std::ptr::eq(*from, module);
            let has = |names: &[&str]| names.iter().any(|name| one.named(name).is_some());
            one.has_more
                || has(&["sa_type"]) && !(is_here && (is_own || own.is_none()))
                || has(&["sa_column", "sa_column_kwargs"]) && !(is_here && is_own)
                || has(&["nullable", "primary_key"]) && !is_own
        };
        call.has_more |= noted.fields.iter().any(is_hidden);
        let option = |name: &str| {
            let value = noted.fields.first().and_then(|(_, one)| one.named(name));
            value.filter(|value| !matches!(value, Expr::None))
        };
        if !call.has_more {
            if let Some(column) = option("sa_column") {
                // Only this `Column` counts then, and nothing else of the field.
                let Some(column) = column_call(self.follow(module, column, 0).1) else {
                    self.hint(module, column, &attribute.place, types, 0);
                    return None;
                };
                field.call = Some(column);
                let mut found = self.column(&field, types)?;
                found.native.takes_null = self.takes_null(&field, None);
                return Some(found);
            }
            if let Some(ty) = option("sa_type") {
                call.arguments.push(("type_".to_owned(), ty.clone()));
            }
            match option("sa_column_kwargs").map(|one| self.follow(module, one, 0).1) {
                Some(Expr::Map(all)) => {
                    for (key, value) in all {
                        match key {
                            Expr::Text(key) => call.arguments.push((key.clone(), value.clone())),
                            _ => call.has_more = true,
                        }
                    }
                }
                Some(Expr::Call(all)) if all.name[..] == ["dict"] => {
                    call.arguments.extend(all.arguments.iter().cloned());
                    call.has_more |= all.has_more;
                }
                Some(_) => call.has_more = true,
                None => {}
            }
        }
        const KEPT: [&str; 2] = ["nullable", "primary_key"];
        let kept = KEPT
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), option(name)?.clone())));
        call.arguments.extend(kept);
        if call.has_more {
            // The rest can name any type, also one of the database.
            self.hint(module, ty, &attribute.place, types, 0);
            if let Some(value) = attribute.value.as_ref() {
                self.hint(module, value, &attribute.place, types, 0);
            }
            if call.named("type_").is_none() {
                field.ty = None;
            }
        }
        field.call = Some(&call);
        let mut found = self.column(&field, types)?;
        if call.has_more {
            return Some(found);
        }
        if KEPT.iter().all(|name| call.named(name).is_none()) {
            // With Pydantic 1, `name: str = None` takes NULL too.
            let is_none = matches!(value, Some(Expr::None)) || own.is_some_and(has_none);
            found.native.takes_null = noted.takes_null.filter(|takes| *takes || !is_none);
        }
        if call.named("type_").is_none() && matches!(found.native.basic, Some(Basic::Text)) {
            let mut all = noted.fields.iter();
            let length = all.find_map(|(from, one)| Some((from, one.named("max_length")?)));
            let length = length.map(|(from, length)| self.follow(from, length, 0).1);
            found.native.longest = match length {
                Some(Expr::Number(length)) => usize::try_from(*length).ok(),
                _ => None,
            };
        }
        Some(found)
    }

    /// Whether this is the `Field` of SQLModel or Pydantic, and not one of the project.
    fn is_field_call(&self, module: &Module, call: &Call) -> bool {
        is(&call.name, "Field") && self.find(module, &call.name).is_none()
    }

    /// The SQL types that code can name which nobody can read here: `lib.Status` as the type of a field,
    /// and `order_status` in `pg_enum(Status, "order_status")`.
    fn hint(&self, module: &Module, expr: &Expr, place: &Place, types: &mut Types, depth: u8) {
        if let Expr::Name(name) = expr {
            types
                .unsure
                .extend(name.last().map(|one| unread(one, place)));
        }
        let (module, expr) = self.follow(module, expr, 0);
        let all: Vec<_> = match expr {
            Expr::Of(_, all) | Expr::Either(all) => all.iter().collect(),
            Expr::Call(call) => {
                let has_name = call.placed().any(|one| matches!(one, Expr::Name(_)));
                let texts = call.arguments.iter().filter_map(|(name, one)| match one {
                    Expr::Text(text) if has_name && name.is_empty() || name == "name" => {
                        Some(unread(text, place))
                    }
                    _ => None,
                });
                types.unsure.extend(texts);
                call.arguments.iter().map(|(_, one)| one).collect()
            }
            _ => return,
        };
        for one in all.into_iter().filter(|_| depth < 9) {
            self.hint(module, one, place, types, depth + 1);
        }
    }

    fn noted<'a>(&'a self, module: &'a Module, ty: &'a Expr, depth: u8) -> Noted<'a> {
        match ty {
            Expr::Of(name, all) if is(name, "Annotated") && !all.is_empty() && depth < 9 => {
                let mut found = self.noted(module, &all[0], depth + 1);
                for one in &all[1..] {
                    match self.follow(module, one, 0) {
                        (module, Expr::Call(call)) if self.is_field_call(module, call) => {
                            found.fields.push((module, call));
                        }
                        (module, Expr::Call(call)) => {
                            let own = self.find(module, &call.name).map(|found| found.item);
                            found.has_more |= matches!(own, Some(Item::Function | Item::Value(..)));
                        }
                        _ => {}
                    }
                }
                found
            }
            Expr::Name(name)
                if depth < 9
                    && let Some(found) = self.find(module, name)
                    && let Item::Value(value, _) = found.item =>
            {
                self.noted(found.module, value, depth + 1)
            }
            _ => Noted {
                takes_null: self.said(module, ty, 0).takes_null,
                fields: Vec::new(),
                has_more: false,
            },
        }
    }
}
