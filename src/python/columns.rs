//! What a column of SQLAlchemy holds, by its type or by the one of its field.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::{Literal, values_of};
use crate::compare::plain;
use crate::python::Python;
use crate::python::enums::{by_any, by_name, by_value, exact, is_literal};
use crate::python::modules::{Found, Module, Owner};
use crate::python::tree::{Call, Expr, Item};
use crate::report::Place;
use crate::rust::Definition::{self, ByHand};
use crate::rust::{Column, Holds, RustType};
use crate::stored::{Basic, Native};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

const UNKNOWN: &str = "the linter does not know the type of this field";
/// Types of Python and Pydantic that are never NULL.
const KNOWN: &[&str] = &[
    "str",
    "EmailStr",
    "int",
    "bool",
    "bytes",
    "float",
    "dict",
    "list",
    "datetime",
    "date",
    "time",
    "timedelta",
    "Decimal",
    "UUID",
];
const LIST: &str = "this field holds a list";

/// The types that columns declare: `Enum("a", "b", name="kind")`. Several tables can have the same.
#[derive(Debug, Default)]
pub(super) struct Types {
    pub(super) all: Vec<RustType>,
    values: Vec<BTreeSet<Literal>>,
    /// Those with a name in the database, but with values that nobody can read here.
    pub(super) unread: Vec<RustType>,
    /// The same, but the class of that name can be in these files.
    pub(super) unsure: Vec<RustType>,
}

impl Types {
    /// `Enum("a", "b")` or a `Literal` in a field. No SQL type has its name.
    pub(super) fn declare_field(&mut self, field: &Field<'_>, all: &BTreeSet<Literal>) -> Holds {
        let count = self.all.len();
        let holds = self.declare(&field.label, &field.place, all);
        self.all[count..]
            .iter_mut()
            .for_each(|ty| ty.is_only_for_field = true);
        holds
    }

    /// The `choices` of a Django field. `more` are values that it can store too.
    pub(super) fn declare_choices(
        &mut self,
        field: &Field<'_>,
        all: &BTreeSet<Literal>,
        more: &BTreeSet<Literal>,
    ) -> Holds {
        let count = self.all.len();
        let holds = self.declare_field(field, all);
        let both: BTreeSet<_> = all.union(more).cloned().collect();
        if let (Some(ty), Some(all), Some(more)) =
            (self.all.get_mut(count), values_of(all), values_of(&both))
        {
            let definition = Definition::Choices { all, more };
            *ty = RustType::new(ty.name.clone(), ty.place.clone(), definition);
            ty.is_only_for_field = true;
        }
        holds
    }

    fn declare(&mut self, name: &str, place: &Place, all: &BTreeSet<Literal>) -> Holds {
        let Some(values) = values_of(all) else {
            return Holds::Unclear(UNKNOWN);
        };
        let known = self.all.iter().zip(&self.values);
        let mut known = known.filter(|(ty, own)| ty.name == name && *own == all);
        let path = match known.next() {
            Some((ty, _)) => &ty.place.path,
            None => {
                let ty = RustType::new(name.to_owned(), place.clone(), exact(values));
                self.all.push(ty);
                self.values.push(all.clone());
                &place.path
            }
        };
        named(name.to_owned(), path)
    }
}

/// A type of the database whose values nobody can read here.
pub(super) fn unread(name: &str, place: &Place) -> RustType {
    RustType::new(name.to_owned(), place.clone(), ByHand)
}

pub(super) fn named(name: String, path: &std::path::Path) -> Holds {
    Holds::Named {
        name,
        package: Some(path.to_string_lossy().into_owned()),
    }
}

/// A field that can be a column.
pub(super) struct Field<'a> {
    pub(super) module: &'a Module,
    /// With the class or the table, for messages.
    pub(super) label: String,
    /// `Column` in a `Table` always says it.
    pub(super) name: Option<&'a str>,
    pub(super) place: Place,
    /// `Status` in `Mapped[Status]`.
    pub(super) ty: Option<&'a Expr>,
    /// `mapped_column(...)`
    pub(super) call: Option<&'a Call>,
    /// The code names the table.
    pub(super) is_certain: bool,
}

/// What the type of a field says.
pub(super) struct Said<'a> {
    pub(super) module: &'a Module,
    pub(super) ty: &'a Expr,
    pub(super) takes_null: Option<bool>,
    /// `mapped_column(...)` in `Annotated[str, mapped_column(...)]`.
    call: Option<&'a Call>,
}

type Stored = (Holds, Option<Basic>);

pub(super) fn basic(values: Values) -> Stored {
    let basic = Basic::of(&values);
    (Holds::Basic(values), Some(basic))
}

/// Python has no largest number, and no column holds one of more than 64 bits.
pub(super) fn whole() -> Stored {
    basic(Values::Number(Amounts::new([(
        i64::MIN.into(),
        u64::MAX.into(),
    )])))
}

/// Whether `values_callable` takes the values, or the names. Nothing if it does something else, as
/// in `str(one.value)`.
fn takes_values(code: &str) -> Option<bool> {
    let is_only = |(at, found): (usize, &str)| {
        let before = code[..at].trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        let after = code[at + found.len()..].trim_start();
        match before.trim_end().chars().last()? {
            // `[one.value for one in all]`
            '[' | '(' => Some(after.starts_with("for ")),
            // `map(lambda one: one.value, all)`
            ':' => Some(after.starts_with(',')),
            _ => None,
        }
    };
    let has = |part: &str| {
        let all: Vec<_> = code.match_indices(part).collect();
        match all[..] {
            [] => Some(false),
            [only] => is_only(only)?.then_some(true),
            _ => None,
        }
    };
    let (values, names) = (has(".value")?, has(".name")?);
    (values != names && !code.contains(" if ")).then_some(values)
}

impl Python {
    pub(super) fn column(&self, field: &Field<'_>, types: &mut Types) -> Option<Column> {
        let said = field.ty.map(|ty| self.said(field.module, ty, 0));
        let mut explicit = None;
        let mut ty = None;
        if let Some(call) = field.call {
            // No `CREATE TABLE` has a system column such as `xmin`.
            if matches!(call.named("system"), Some(Expr::Flag(true))) {
                return None;
            }
            let is_type = |one: &&Expr| {
                const OTHER: &[&str] = &[
                    "ForeignKey",
                    "Identity",
                    "Sequence",
                    "Computed",
                    "CheckConstraint",
                    "FetchedValue",
                ];
                !matches!(one, Expr::Call(call) if OTHER.contains(&call.last()))
            };
            let mut placed = call.placed().peekable();
            let first = placed
                .peek()
                .map(|one| self.follow(field.module, one, 0).1.clone());
            match (first, call.named("name")) {
                (Some(Expr::Text(name)), _) => {
                    explicit = Some(name);
                    placed.next();
                }
                (_, Some(name)) => match self.follow(field.module, name, 0).1 {
                    Expr::Text(name) => explicit = Some(name.clone()),
                    _ => return None,
                },
                // `Column(NAME, String)`, with a name that nobody can read here.
                (Some(first), None) => {
                    let has_type = call.placed().skip(1).any(|one| is_type(&one));
                    if self.is_name(field.module, &first, has_type) {
                        return None;
                    }
                }
                (None, None) => {}
            }
            ty = call.named("type_").or_else(|| placed.find(is_type));
        }
        // Python gives `__token` another name.
        let own = field.name.filter(|name| !name.starts_with("__"));
        let name = explicit.or_else(|| own.map(str::to_owned))?;
        let outer = said.as_ref().and_then(|said| said.call);
        let (module, ty) = match (ty, &said, outer) {
            (Some(ty), ..) => (field.module, Some(ty)),
            (None, Some(said), Some(call)) => {
                (said.module, call.named("type_").or(call.placed().next()))
            }
            _ => (field.module, None),
        };
        let longest = ty.and_then(|ty| self.longest(module, ty));
        let (holds, basic) = match (ty, &said) {
            (Some(ty), _) => self.declared(field, (module, ty), said.as_ref(), types),
            (None, Some(said)) => self.annotated(field, said, types),
            (None, None) => (Holds::Unclear(UNKNOWN), None),
        };
        Some(Column {
            field: field.label.clone(),
            name,
            is_explicit: field.is_certain,
            place: field.place.clone(),
            holds,
            native: Native {
                takes_null: self.takes_null(field, said.as_ref()),
                basic,
                is_column: !field.call.is_some_and(|call| call.has_more),
                is_written: false,
                longest,
            },
        })
    }

    pub(super) fn takes_null(&self, field: &Field<'_>, said: Option<&Said<'_>>) -> Option<bool> {
        // `Column = partial(Column, nullable=False)` and functions of the project can say more.
        let is_own = |call: &Call| self.find(field.module, &call.name).is_some();
        let has_more = |call: &Call| call.has_more || is_own(call);
        let option = |name: &str| field.call.and_then(|call| call.named(name));
        match (option("nullable"), option("primary_key"), said) {
            (Some(Expr::Flag(nullable)), ..) => Some(*nullable),
            (Some(_), ..) | (_, Some(_), _) => None,
            _ if field.call.is_some_and(has_more) => None,
            (.., Some(said)) => said.takes_null,
            _ => Some(true),
        }
    }

    /// 20 in `String(20)`. `Text(500)` only helps MySQL to choose a type.
    fn longest(&self, module: &Module, ty: &Expr) -> Option<usize> {
        const TEXTS: &[&str] = &[
            "string",
            "autostring",
            "unicode",
            "varchar",
            "nvarchar",
            "char",
            "nchar",
        ];
        let (module, Expr::Call(call)) = self.follow(module, ty, 0) else {
            return None;
        };
        if !TEXTS.contains(&&*call.last().to_lowercase()) || self.find(module, &call.name).is_some()
        {
            return None;
        }
        let length = call.placed().next().or_else(|| call.named("length"))?;
        match self.follow(module, length, 0).1 {
            Expr::Number(length) => usize::try_from(*length).ok(),
            _ => None,
        }
    }

    /// Whether the first argument of `Column` is its name, and not its type.
    fn is_name(&self, module: &Module, first: &Expr, has_type: bool) -> bool {
        let path = match first {
            Expr::Name(path) => path,
            Expr::Call(call) => &call.name,
            _ => return true,
        };
        let last = path.last().map_or("", String::as_str);
        if matches!(&*path[0], "sqlalchemy" | "sqlmodel") && last.starts_with(char::is_uppercase) {
            return false;
        }
        // `Names.ID` and `Names.ID.value`
        let is_class = |path: &[String]| {
            let found = self.find(module, path);
            found.is_some_and(|found| matches!(found.item, Item::Class(_)))
        };
        let is_constant = !is_class(path) && (1..path.len()).any(|end| is_class(&path[..end]));
        // `TEXT` and others are types, and `STATUS_COLUMN` is the name of a column.
        let is_large = last.contains('_') && last.chars().all(|c| !c.is_lowercase());
        has_type || is_constant || is_large
    }

    /// Take `Optional` and `Annotated` off a type.
    pub(super) fn said<'a>(&'a self, module: &'a Module, ty: &'a Expr, depth: u8) -> Said<'a> {
        let only = |takes_null: Option<bool>| Said {
            module,
            ty,
            takes_null,
            call: None,
        };
        let is = |name: &[String], wanted: &str| name.last().is_some_and(|last| last == wanted);
        let inner = |ty: &'a Expr| self.said(module, ty, depth + 1);
        match ty {
            _ if depth > 9 => only(None),
            Expr::Of(name, all) if is(name, "Optional") && all.len() == 1 => Said {
                takes_null: Some(true),
                ..inner(&all[0])
            },
            Expr::Of(name, all) if is(name, "Union") => self.either(module, ty, all, depth),
            Expr::Either(all) => self.either(module, ty, all, depth),
            Expr::Of(name, all) if is(name, "Annotated") && !all.is_empty() => {
                let call = all.iter().find_map(|one| match one {
                    Expr::Call(call) if call.last() == "mapped_column" => Some(call),
                    _ => None,
                });
                Said {
                    takes_null: None,
                    call,
                    ..inner(&all[0])
                }
            }
            Expr::Name(name) => match self.find(module, name) {
                // The name of a list of values stays, for messages.
                Some(Found {
                    module: other,
                    item: Item::Value(value, _),
                }) if !matches!(value, Expr::Of(of, _) if is_literal(of)) => {
                    self.said(other, value, depth + 1)
                }
                Some(_) => only(Some(false)),
                None => {
                    let is_known = name.last().is_some_and(|last| KNOWN.contains(&&**last));
                    only(is_known.then_some(false))
                }
            },
            Expr::Of(..) => only(Some(false)),
            _ => only(None),
        }
    }

    fn either<'a>(
        &'a self,
        module: &'a Module,
        ty: &'a Expr,
        all: &'a [Expr],
        depth: u8,
    ) -> Said<'a> {
        let has_none = all.iter().any(|one| matches!(one, Expr::None));
        let rest: Vec<_> = all
            .iter()
            .filter(|one| !matches!(one, Expr::None))
            .collect();
        match rest[..] {
            [only] if has_none => Said {
                takes_null: Some(true),
                ..self.said(module, only, depth + 1)
            },
            _ => Said {
                module,
                ty,
                takes_null: has_none.then_some(true),
                call: None,
            },
        }
    }

    /// `String(20)`, `Enum(Status)` or a type of the project.
    fn declared(
        &self,
        field: &Field<'_>,
        (module, ty): (&Module, &Expr),
        said: Option<&Said<'_>>,
        types: &mut Types,
    ) -> Stored {
        const TEXTS: &[&str] = &[
            "string",
            "autostring",
            "text",
            "unicode",
            "unicodetext",
            "varchar",
            "char",
            "nvarchar",
            "nchar",
            "tinytext",
            "mediumtext",
            "longtext",
            "citext",
        ];
        const NUMBERS: &[&str] = &[
            "integer",
            "int",
            "biginteger",
            "smallinteger",
            "bigint",
            "smallint",
            "tinyint",
            "mediumint",
        ];
        let (module, ty) = self.follow(module, ty, 0);
        let (name, call) = match ty {
            Expr::Name(name) => (name, None),
            Expr::Call(call) => (&call.name, Some(call)),
            _ => return (Holds::Unclear(UNKNOWN), None),
        };
        if self.find(module, name).is_some() {
            // Such as `EnumText(Status)`. Most of them write the names or the values.
            let given = call.and_then(|call| self.enum_of(module, call.placed().next()?));
            let own = said.and_then(|said| self.enum_of(said.module, said.ty));
            // `pg_enum(Status, "order_status")` can name the SQL type.
            if given.is_some()
                && let Some(call) = call
            {
                let texts = call.arguments.iter().filter_map(|(_, one)| match one {
                    Expr::Text(text) => Some(unread(text, &field.place)),
                    _ => None,
                });
                types.unsure.extend(texts);
            }
            let why = "the code writes this column with a type of its own";
            let holds = given.or(own).map_or(Holds::Unclear(why), |owner| {
                named(by_any(&owner.class.name), &owner.class.place.path)
            });
            self.declare_inner(module, ty, types, 0);
            return (holds, None);
        }
        let last = name.last().map(|last| last.to_lowercase());
        match last.as_deref().unwrap_or_default() {
            "enum" => call.map_or((Holds::Unclear(UNKNOWN), None), |call| {
                (self.listed(field, module, call, types), None)
            }),
            "boolean" | "bool" => (Holds::Bool, Some(Basic::Bool)),
            "largebinary" | "bytea" | "blob" | "binary" | "varbinary" => {
                basic(Values::Bytes(Bytes::any()))
            }
            "array" => {
                self.declare_inner(module, ty, types, 0);
                (Holds::Unclear(LIST), None)
            }
            // The member of an enum goes to the database as the text or the number that it is.
            last if TEXTS.contains(&last) => {
                let own = said.and_then(|said| self.written(said, field, types, false));
                let text = basic(Values::Text(Rule::any()));
                own.map_or(text, |holds| (holds, Some(Basic::Text)))
            }
            last if NUMBERS.contains(&last) => {
                let own = said.and_then(|said| self.written(said, field, types, true));
                let (all, number) = whole();
                (own.unwrap_or(all), number)
            }
            _ => {
                self.declare_inner(module, ty, types, 0);
                (Holds::Unclear(UNKNOWN), None)
            }
        }
    }

    /// The SQL types that a type names inside, as in `ARRAY(Enum(Status, name="order_status"))`.
    pub(super) fn declare_inner(&self, module: &Module, ty: &Expr, types: &mut Types, depth: u8) {
        let (module, Expr::Call(call)) = self.follow(module, ty, 0) else {
            return;
        };
        if call.last().eq_ignore_ascii_case("enum") && self.find(module, &call.name).is_none() {
            let field = Field {
                module,
                label: String::new(),
                name: None,
                place: call.place.clone(),
                ty: None,
                call: None,
                is_certain: false,
            };
            self.listed(&field, module, call, types);
        } else if depth < 9 {
            let all = call.placed();
            all.for_each(|one| self.declare_inner(module, one, types, depth + 1));
        }
    }

    /// The enum or `Literal` in a field whose column is a plain text or number.
    fn written(
        &self,
        said: &Said<'_>,
        field: &Field<'_>,
        types: &mut Types,
        is_number: bool,
    ) -> Option<Holds> {
        if let Some(owner) = self.enum_of(said.module, said.ty) {
            let kind = self.kind(owner, 0);
            let class = owner.class;
            let name = match kind.is_text || is_number {
                true => by_value(&class.name),
                false => by_any(&class.name),
            };
            return Some(named(name, &class.place.path));
        }
        self.literal(said, field, types)
    }

    pub(super) fn enum_of<'a>(&'a self, module: &'a Module, ty: &Expr) -> Option<Owner<'a>> {
        let Expr::Name(name) = ty else {
            return None;
        };
        let found = self.find(module, name)?;
        let Item::Class(class) = found.item else {
            return None;
        };
        let module = found.module;
        let owner = Owner { module, class };
        self.kind(owner, 0).is_enum.then_some(owner)
    }

    /// `Literal["a", "b"]`, or the name of one.
    fn literal(&self, said: &Said<'_>, field: &Field<'_>, types: &mut Types) -> Option<Holds> {
        match said.ty {
            Expr::Of(name, all) if is_literal(name) => {
                let all = self.literals(said.module, all, 0)?;
                Some(types.declare_field(field, &all))
            }
            Expr::Name(name) => {
                let found = self.find(said.module, name)?;
                let Item::Value(Expr::Of(of, _), place) = found.item else {
                    return None;
                };
                let own = name.last().filter(|_| is_literal(of))?;
                Some(named(own.clone(), &place.path))
            }
            _ => None,
        }
    }

    /// The type that SQLAlchemy takes for `Mapped[Status]`.
    fn annotated(&self, field: &Field<'_>, said: &Said<'_>, types: &mut Types) -> Stored {
        if let Some(owner) = self.enum_of(said.module, said.ty) {
            let class = owner.class;
            let name = match self.has_map {
                true => {
                    let ty = self.enum_types(owner, self.kind(owner, 0)).pop();
                    types.unread.extend(ty);
                    by_any(&class.name)
                }
                false => {
                    let members = self.members(owner, self.kind(owner, 0));
                    let names = members.map(|all| all.names);
                    names.map(|all| types.declare(&class.name, &class.place, &all));
                    by_name(&class.name)
                }
            };
            return (named(name, &class.place.path), None);
        }
        if let Some(holds) = self.literal(said, field, types) {
            return (holds, None);
        }
        let name = match said.ty {
            Expr::Name(name) if self.find(said.module, name).is_none() => name.last(),
            Expr::Of(name, _) => name.last(),
            _ => None,
        };
        match name.map_or("", String::as_str) {
            "str" | "EmailStr" => basic(Values::Text(Rule::any())),
            "int" => whole(),
            "bool" => (Holds::Bool, Some(Basic::Bool)),
            "bytes" => basic(Values::Bytes(Bytes::any())),
            "list" | "List" | "Sequence" | "set" | "Set" => (Holds::Unclear(LIST), None),
            _ => {
                // It can be an enum of another package, and the SQL type of that name is its own then.
                let own = match said.ty {
                    Expr::Name(name) => name.last().filter(|last| !KNOWN.contains(&&***last)),
                    _ => None,
                };
                types
                    .unsure
                    .extend(own.map(|own| unread(own, &field.place)));
                (Holds::Unclear(UNKNOWN), None)
            }
        }
    }

    /// `Enum(Status)`, or `Enum("new", "paid", name="order_status")`.
    fn listed(&self, field: &Field<'_>, module: &Module, call: &Call, types: &mut Types) -> Holds {
        // If not, the name is the one of a rule, and the database has no such type.
        let is_native = !matches!(call.named("native_enum"), Some(Expr::Flag(false)));
        let own = call.named("name").filter(|_| is_native);
        let own = match own.map(|name| self.follow(module, name, 0).1) {
            Some(Expr::Text(name)) => Some(name.as_str()),
            _ => None,
        };
        let unread = |name: &str| unread(name, &field.place);
        let all: Vec<_> = call.placed().collect();
        if let [only] = all[..]
            && let (module, ty) = self.follow(module, only, 0)
            && let Some(owner) = self.enum_of(module, ty)
        {
            let class = owner.class;
            let is_other = |own: &&str| plain(own) != plain(&class.name);
            let own = own.filter(is_other).unwrap_or(&class.name);
            // SQLAlchemy stores the names, if nothing says something else.
            let way = match call.named("values_callable") {
                None if !call.has_more => Some(false),
                Some(Expr::Lambda(code)) => match takes_values(code) {
                    None => {
                        types.unread.extend(is_native.then(|| unread(own)));
                        return Holds::Unclear("the code changes the values of this enum");
                    }
                    way => way,
                },
                _ => None,
            };
            let kind = self.kind(owner, 0);
            let (name, all) = match (way, self.members(owner, kind)) {
                (Some(true), Some(members)) => (by_value(&class.name), members.values),
                (Some(false), Some(members)) => (by_name(&class.name), Some(members.names)),
                _ => (by_any(&class.name), None),
            };
            match all {
                _ if !is_native => {}
                Some(all) => {
                    types.declare(own, &class.place, &all);
                }
                // The last one is for both ways.
                None => {
                    let ty = self.enum_types(owner, kind).pop();
                    types.unread.extend(ty.map(|mut ty| {
                        own.clone_into(&mut ty.name);
                        ty
                    }));
                }
            }
            return named(name, &class.place.path);
        }
        let Some(values) = self.values(module, call) else {
            types.unread.extend(own.map(unread));
            // `Enum(Status)` takes the name of a class that nobody can read here.
            if let ([Expr::Name(path)], None, true) = (&all[..], own, is_native) {
                types.unsure.extend(path.last().map(|last| unread(last)));
            }
            return Holds::Unclear(UNKNOWN);
        };
        match own {
            Some(own) => types.declare(own, &field.place, &values),
            None => types.declare_field(field, &values),
        }
    }

    /// The values that `Enum(...)` has itself.
    fn values(&self, module: &Module, call: &Call) -> Option<BTreeSet<Literal>> {
        let all: Vec<_> = call.placed().collect();
        // `Enum(*[one.value for one in Status])` and `Enum(*STATUSES)`
        let spread = call.spread.as_deref().filter(|_| all.is_empty());
        let spread = spread.map(|one| self.follow(module, one, 0));
        let (module, all) = match spread {
            Some((module, Expr::List(all))) => (module, all.iter().collect()),
            Some((module, Expr::Each(code, from))) => {
                let owner = self.enum_of(module, &Expr::Name(from.clone()));
                let members = owner.and_then(|one| self.members(one, self.kind(one, 0)));
                let all = members.and_then(|all| match takes_values(code)? {
                    true => all.values,
                    false => Some(all.names),
                });
                return all;
            }
            _ if call.has_more && call.spread.is_some() => return None,
            _ => (module, all),
        };
        let texts = all.iter().map(|one| match self.follow(module, one, 0).1 {
            Expr::Text(text) => Some(Literal::Text(text.clone())),
            _ => None,
        });
        texts.collect()
    }
}
