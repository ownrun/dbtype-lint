//! Read the rules of Rust types: enums, `nutype` newtypes, and newtypes that check their text in
//! `FromStr`, `TryFrom` or a constructor.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use quote::ToTokens;
use regex_syntax::hir::{Hir, Look};
use syn::parse::Parser as _;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{
    Attribute, BinOp, Block, Expr, ExprCall, ExprMethodCall, FnArg, GenericArgument, ImplItem,
    Item, ItemEnum, ItemStruct, Lit, Meta, Pat, Path as SynPath, PathArguments, RangeLimits,
    Signature, Stmt, Token, Type, UnOp, Visibility,
};

use crate::code::Language;
use crate::report::{Finding, Kind, Place, Unreadable};
use crate::stored::{Basic, Native};
use crate::typescript::prisma::{PRISMA, is_prisma};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::{self, Step, Test};
use crate::values::pattern::Pattern;
use crate::values::rule::{Rule, Set};
use crate::{Values, plain};

type FilePath = Arc<Path>;

#[derive(Debug)]
pub enum Definition {
    Struct(ItemStruct),
    Enum(ItemEnum),
    /// All values of a type in another language.
    Given(Result<Reading, Unreadable>),
    /// The constants of a Go type. Code can make other values too.
    Constants(Values),
    /// A type without a rule, that holds all of these.
    Free(Values),
    /// The type of a Rust field, and what `#[validate(...)]` says about it.
    Checked(Box<Type>, Vec<Meta>),
    /// All ways in which code could write an enum of Java or Kotlin.
    Ways(Vec<Values>),
    /// A method writes other texts than the constants.
    ByHand,
    /// A struct or an interface in another language.
    Row {
        table: Option<String>,
        columns: Vec<Column>,
    },
}

/// A field in another language than Rust.
#[derive(Debug, Clone)]
pub struct Column {
    /// For messages, with its type.
    pub field: String,
    pub name: String,
    /// The code names the column. Otherwise it is the name of the field.
    pub is_explicit: bool,
    pub place: Place,
    pub holds: Holds,
    pub native: Native,
}

#[derive(Debug, Clone)]
pub enum Holds {
    Named {
        name: String,
        /// The other package that the code names. If not, a type of this file or package is meant.
        package: Option<String>,
    },
    Plain,
    /// A type of the language itself, and all its values.
    Basic(Values),
    Bool,
    Unclear(&'static str),
}

#[derive(Debug)]
pub struct RustType {
    pub name: String,
    pub place: Place,
    definition: Definition,
    path: FilePath,
}

#[derive(Debug)]
struct Function {
    signature: Signature,
    block: Block,
    path: FilePath,
    /// Code outside of the type can call it.
    is_public: bool,
}

/// What a Rust type accepts.
#[derive(Debug, Clone)]
pub struct Reading {
    pub values: Values,
    /// A step that the linter cannot read. The type accepts no more than `values`, maybe less.
    pub unread: Option<Unreadable>,
    /// Exactly the ASCII texts that the type accepts, if all that is unread is a length in bytes.
    pub ascii: Option<Values>,
}

impl Reading {
    pub const fn exact(values: Values) -> Self {
        Self {
            values,
            unread: None,
            ascii: None,
        }
    }

    /// Exactly the ASCII texts that the type accepts, if they are known.
    fn on_ascii(&self) -> Option<Values> {
        match self.unread {
            None => Some(self.values.and(&Values::ascii())),
            Some(_) => self.ascii.clone(),
        }
    }

    /// What a type accepts that can be made in both ways.
    pub fn or(self, other: Self) -> Self {
        let ascii = self.on_ascii().zip(other.on_ascii());
        let unread = self.unread.or(other.unread);
        Self {
            values: self.values.or(&other.values),
            ascii: ascii
                .filter(|_| unread.is_some())
                .map(|(one, two)| one.or(&two)),
            unread,
        }
    }
}

/// What a struct field holds.
#[derive(Debug, Clone, Copy)]
pub enum Held<'a> {
    Type(&'a RustType),
    /// A text, a whole number or bytes, without a rule.
    Plain,
    Bool,
    /// Why the linter cannot tell.
    Unclear(&'static str),
}

/// A field of a struct that can be a row of a table.
#[derive(Debug)]
pub struct Field<'a> {
    pub name: String,
    pub place: Place,
    pub held: Held<'a>,
    /// The name of its column in the code.
    pub column: String,
    pub native: Native,
    /// Diesel names the table, so the name of the struct does not matter.
    is_certain: bool,
    /// The code names the table. A field of a base class can be in several.
    pub names_table: bool,
}

impl RustType {
    pub fn new(name: String, place: Place, definition: Definition) -> Self {
        Self {
            name,
            path: Arc::clone(&place.path),
            place,
            definition,
        }
    }

    pub const fn is_row(&self) -> bool {
        matches!(self.definition, Definition::Row { .. })
    }

    /// Whether an SQL type has this name. `Order$Status` in Java can be `status` or `order_status`.
    pub fn is_called(&self, sql: &str) -> bool {
        let last = self.name.rsplit('$').next().unwrap_or(&self.name);
        [&self.name, last]
            .iter()
            .any(|name| plain(name) == plain(sql))
    }

    /// Whether code can make other values than those that are known.
    pub const fn is_open(&self) -> bool {
        matches!(self.definition, Definition::Constants(_))
    }

    /// The table that Diesel writes this struct to: `diesel(table_name = users)`.
    fn table(&self) -> Option<String> {
        let Definition::Struct(item) = &self.definition else {
            return None;
        };
        let new = found(&item.attrs, ("diesel", "table_name"));
        let old = found(&item.attrs, ("table_name", ""));
        let sea = found(&item.attrs, ("sea_orm", "table_name"));
        new.iter().chain(&old).chain(&sea).find_map(identifier)
    }

    /// Whether the name is the one of the table, or its singular: `User` for `users`.
    pub fn is_named_after(&self, table: &str) -> bool {
        let (mut name, table) = (plain(&self.name), plain(table));
        if self.is_row() {
            // Such as `OrderRow` or `OrdersTable`.
            let ends = ["row", "table", "entity", "model", "record"];
            let short = ends.iter().find_map(|end| name.strip_suffix(end));
            name = short
                .filter(|short| !short.is_empty())
                .unwrap_or(&name)
                .to_owned();
        }
        let is_plural = |ending: &str, plural: &str| {
            let start = name.strip_suffix(ending);
            start.is_some_and(|start| table.strip_prefix(start) == Some(plural))
        };
        name == table || is_plural("", "s") || is_plural("", "es") || is_plural("y", "ies")
    }

    /// Whether this is a struct for the rows of the table.
    fn is_row_of(&self, table: &str) -> bool {
        match &self.definition {
            Definition::Struct(_) => match self.table() {
                Some(name) => table.rsplit('.').next() == Some(&name.to_lowercase()),
                None => self.is_named_after(table),
            },
            Definition::Row { table: own, .. } => match own {
                Some(name) => plain(name) == plain(table),
                None => self.is_named_after(table),
            },
            _ => false,
        }
    }

    /// The fields that hold the column of its table. Several only if the code is wrong.
    fn fields<'a>(&'a self, source: &'a Crate, column: &str) -> Vec<Field<'a>> {
        let item = match &self.definition {
            Definition::Struct(item) => item,
            Definition::Row {
                table: own,
                columns,
            } => {
                let is_meant = |one: &&Column| match one.is_explicit {
                    true => one.name.to_lowercase() == column,
                    false => plain(&one.name) == plain(column),
                };
                let found = columns.iter().filter(is_meant);
                return found
                    .map(|one| Field {
                        name: one.field.clone(),
                        place: one.place.clone(),
                        held: source.held_in(&one.holds, self),
                        is_certain: own.is_some() || one.is_explicit,
                        names_table: own.is_some(),
                        column: one.name.clone(),
                        native: match own.is_some() || one.is_explicit {
                            true => one.native.clone(),
                            false => Native::default(),
                        },
                    })
                    .collect();
            }
            _ => return Vec::new(),
        };
        let mut fields = self.struct_fields(source, item, self.table().is_some());
        fields.retain(|field| field.column.to_lowercase() == column);
        fields
    }

    fn struct_fields<'a>(
        &self,
        source: &'a Crate,
        item: &ItemStruct,
        is_certain: bool,
    ) -> Vec<Field<'a>> {
        // Others can be only written, or filled by hand.
        let derives = metas(&item.attrs).into_iter();
        let derives: Vec<_> = derives
            .filter(|meta| meta.path().is_ident("derive"))
            .flat_map(|meta| flat(meta.to_token_stream()))
            .collect();
        let has = |names: &[&str]| derives.iter().any(|one| names.contains(&one.as_str()));
        let (is_read, is_named) = (has(READ), has(NAMED));
        let checked = |field: &str| {
            let name = format!("{}.{field}", self.name);
            let mut all = source.types.iter();
            all.find(|ty| {
                matches!(ty.definition, Definition::Checked(..))
                    && ty.name == name
                    && ty.path == self.path
            })
        };
        let named = item.fields.iter().filter_map(|field| {
            let ident = field.ident.as_ref()?;
            let (name, is_unread) = column_name(&field.attrs, ident)?;
            Some(Field {
                native: Native {
                    is_column: is_named && !is_computed(&field.attrs),
                    ..match is_read && !is_unread && !is_converted(&field.attrs) {
                        true => source.native(&field.ty),
                        false => Native::default(),
                    }
                },
                column: name,
                name: format!("{}.{}", self.name, ident),
                place: place(&self.path, ident.span()),
                held: if is_unread {
                    Held::Unclear("the database gets another type than the one of this field")
                } else {
                    let is_checked = !found(&field.attrs, ("validate", "")).is_empty();
                    let rule = || checked(&ident.to_string()).map(Held::Type);
                    match source.held_by(&field.ty, self) {
                        Held::Plain if is_checked => rule().unwrap_or(Held::Plain),
                        held => held,
                    }
                },
                is_certain,
                names_table: false,
            })
        });
        named.collect()
    }
}

/// The traits of structs that a query fills, from sqlx, Diesel and SeaORM.
const READ: &[&str] = &[
    "FromRow",
    "Queryable",
    "QueryableByName",
    "DeriveEntityModel",
];

/// The traits that need a column with the name of each field. `Queryable` goes by the position.
const NAMED: &[&str] = &[
    "Selectable",
    "Insertable",
    "AsChangeset",
    "DeriveEntityModel",
];

/// Such as `diesel(select_expression = ...)` and `sea_orm(ignore)`.
fn is_computed(attributes: &[Attribute]) -> bool {
    let named = ["diesel", "sea_orm"].into_iter();
    let mut options = named.flat_map(|name| {
        let all = found(attributes, (name, "")).into_iter();
        all.flat_map(|meta| options(&meta)).collect::<Vec<_>>()
    });
    let names = ["select_expression", "skip_insertion", "ignore"];
    options.any(|one| names.iter().any(|name| one.path().is_ident(name)))
}

/// `sqlx(try_from = "String")` and others turn the value of the column into another one.
fn is_converted(attributes: &[Attribute]) -> bool {
    let known = [
        "rename",
        "column_name",
        "primary_key",
        "auto_increment",
        "unique",
        "indexed",
    ];
    let named = ["sqlx", "diesel", "sea_orm"].into_iter();
    let mut options = named.flat_map(|name| {
        let all = found(attributes, (name, "")).into_iter();
        all.flat_map(|meta| options(&meta)).collect::<Vec<_>>()
    });
    options.any(|one| !known.iter().any(|name| one.path().is_ident(name)))
}

/// The column of a field, and whether Diesel stores another type. Nothing if it has no column.
fn column_name(attributes: &[Attribute], ident: &syn::Ident) -> Option<(String, bool)> {
    let has = |library, option| !found(attributes, (library, option)).is_empty();
    if has("sqlx", "skip") || has("sqlx", "flatten") || has("diesel", "embed") {
        return None;
    }
    let renames = [
        ("sqlx", "rename"),
        ("diesel", "column_name"),
        ("column_name", ""),
        ("sea_orm", "column_name"),
    ];
    let mut renames = renames.iter().flat_map(|one| found(attributes, *one));
    let name = match renames.next() {
        Some(rename) => identifier(&rename)?,
        None => ident.to_string().trim_start_matches("r#").to_owned(),
    };
    let is_converted = has("diesel", "serialize_as") || has("diesel", "deserialize_as");
    Some((name, is_converted))
}

/// The name in `table_name = schema::users` or `table_name = "users"`.
fn identifier(option: &Meta) -> Option<String> {
    let name = match option {
        Meta::NameValue(pair) => match &pair.value {
            Expr::Path(path) => last_segment(&path.path),
            _ => literal(option)?,
        },
        _ => return None,
    };
    Some(name.trim_start_matches("r#").to_owned())
}

/// The source of a crate.
#[derive(Debug, Default)]
pub struct Crate {
    pub types: Vec<RustType>,
    /// By type, or an empty name for free functions, and by name.
    functions: BTreeMap<(String, String), Vec<Function>>,
    constants: BTreeMap<(String, String), Vec<(FilePath, Expr)>>,
    macros: BTreeMap<String, (Vec<String>, TokenStream)>,
    /// Macros can be used before the file that defines them is read.
    calls: Vec<(FilePath, SynPath, TokenStream)>,
    pub findings: Vec<Finding>,
    pub language: Language,
    /// The columns in `COALESCE(name, '')` and `IFNULL(name, '')` anywhere in the code.
    pub replaced: BTreeSet<String>,
    /// The structs for the rows of a table, by its name and the number of types when it was asked.
    rows: RefCell<BTreeMap<(String, usize), Vec<usize>>>,
}

fn place(path: &FilePath, span: Span) -> Place {
    let (start, end) = (span.start(), span.end());
    let width = if end.line == start.line {
        end.column.saturating_sub(start.column)
    } else {
        usize::from(u16::MAX)
    };
    Place {
        path: Arc::clone(path),
        line: start.line.max(1),
        column: start.column + 1,
        width,
    }
}

fn last_segment(path: &SynPath) -> String {
    path.segments
        .last()
        .map(|segment| segment.ident.to_string())
        .unwrap_or_default()
}

fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let condition = attribute.meta.to_token_stream().to_string();
        attribute.path().is_ident("cfg")
            && condition
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "test")
            && !condition.contains("not")
    })
}

/// The one in the same file, or the only one. Nothing if several could be meant.
fn one<'a, T, S: ToTokens + 'a>(
    found: &'a [T],
    path: &FilePath,
    parts: impl Fn(&'a T) -> (&'a FilePath, &'a S),
) -> Option<&'a T> {
    let near: Vec<_> = found.iter().filter(|one| parts(one).0 == path).collect();
    let all: Vec<_> = if near.is_empty() {
        found.iter().collect()
    } else {
        near
    };
    let text = |one: &'a T| parts(one).1.to_token_stream().to_string();
    let first = *all.first()?;
    all.iter()
        .skip(1)
        .all(|other| text(other) == text(first))
        .then_some(first)
}

impl Crate {
    pub fn read(&mut self, path: &FilePath, text: &str) {
        match syn::parse_file(text) {
            Ok(file) => self.read_items(path, file.items),
            Err(err) => self.findings.push(Finding {
                kind: Kind::NotChecked,
                rule: None,
                title: "cannot read this Rust file".to_owned(),
                places: vec![(place(path, err.span()), err.to_string())],
                notes: Vec::new(),
            }),
        }
    }

    /// Read what simple macros of the crate produce. Call this after the last file.
    pub fn expand_macros(&mut self) {
        std::mem::take(&mut self.calls)
            .into_iter()
            .for_each(|(path, name, arguments)| {
                let Some((parameters, body)) = self.macros.get(&last_segment(&name)) else {
                    return;
                };
                let values = split_commas(arguments);
                if values.len() != parameters.len() {
                    return;
                }
                let values: BTreeMap<_, _> = parameters.iter().cloned().zip(values).collect();
                // The macro can be in another file, so show the place where it is used.
                let made = substitute(body.clone(), &values, name.span());
                if let Ok(file) = syn::parse2::<syn::File>(made) {
                    self.read_items(&path, file.items);
                }
            });
    }

    fn read_items(&mut self, path: &FilePath, items: Vec<Item>) {
        items.into_iter().for_each(|item| match item {
            Item::Mod(module) if !is_test(&module.attrs) => {
                let (_, items) = module.content.unwrap_or_default();
                self.read_items(path, items);
            }
            Item::Struct(item) => {
                let name = item.ident.clone();
                self.read_validated(path, &item);
                self.read_type(path, &name, Definition::Struct(item));
            }
            Item::Enum(item) => {
                let name = item.ident.clone();
                self.read_type(path, &name, Definition::Enum(item));
            }
            Item::Fn(item) if !is_test(&item.attrs) => {
                let function = Function {
                    is_public: false,
                    signature: item.sig,
                    block: *item.block,
                    path: Arc::clone(path),
                };
                let name = function.signature.ident.to_string();
                self.add_function(String::new(), name, function);
            }
            Item::Const(item) if !is_test(&item.attrs) => {
                self.add_constant(path, String::new(), &item.ident, *item.expr);
            }
            // A pattern in a `LazyLock`.
            Item::Static(item) if !is_test(&item.attrs) => {
                self.add_constant(path, String::new(), &item.ident, *item.expr);
            }
            Item::Impl(item) if !is_test(&item.attrs) => {
                let Type::Path(ty) = &*item.self_ty else {
                    return;
                };
                // Reading a stored value back makes no new one.
                let trait_name = item.trait_.as_ref().map(|(_, path, _)| last_segment(path));
                if matches!(
                    trait_name.as_deref(),
                    Some("Decode" | "FromRow" | "FromSql")
                ) {
                    return;
                }
                let made_from = item.trait_.as_ref().map(|(_, path, _)| conversion(path));
                let ty = last_segment(&ty.path);
                item.items.into_iter().for_each(|item| match item {
                    ImplItem::Fn(item) if !is_test(&item.attrs) => {
                        let function = Function {
                            is_public: made_from.is_some()
                                || !matches!(item.vis, Visibility::Inherited),
                            signature: item.sig,
                            block: item.block,
                            path: Arc::clone(path),
                        };
                        let own = function.signature.ident.to_string();
                        let name = match &made_from {
                            Some(Some(name)) => (*name).to_owned(),
                            // Not a function that is called by this name alone.
                            Some(None) => format!("{}::{own}", trait_name.as_deref().unwrap_or("")),
                            None => own,
                        };
                        self.add_function(ty.clone(), name, function);
                    }
                    ImplItem::Const(item) => {
                        self.add_constant(path, ty.clone(), &item.ident, item.expr);
                    }
                    _ => {}
                });
            }
            Item::Macro(item) => match item.ident {
                Some(name) => {
                    if let Some(definition) = macro_definition(item.mac.tokens) {
                        self.macros.insert(name.to_string(), definition);
                    }
                }
                None => self
                    .calls
                    .push((Arc::clone(path), item.mac.path, item.mac.tokens)),
            },
            _ => {}
        });
    }

    /// The fields with `#[validate(...)]`, if the struct is a row. Others can be the body of a
    /// request.
    fn read_validated(&mut self, path: &FilePath, item: &ItemStruct) {
        let derives = metas(&item.attrs).into_iter();
        let mut derives = derives
            .filter(|meta| meta.path().is_ident("derive"))
            .flat_map(|meta| flat(meta.to_token_stream()));
        let is_row = derives.any(|one| READ.contains(&&*one) || NAMED.contains(&&*one));
        if !is_row || is_test(&item.attrs) {
            return;
        }
        for field in &item.fields {
            let rules = found(&field.attrs, ("validate", "")).into_iter();
            let rules: Vec<_> = rules.flat_map(|one| options(&one)).collect();
            let has_rule = rules
                .iter()
                .any(|one| !one.path().is_ident("required") && !one.path().is_ident("nested"));
            if let Some(ident) = field.ident.as_ref().filter(|_| has_rule) {
                let definition = Definition::Checked(Box::new(field.ty.clone()), rules);
                self.types.push(RustType::new(
                    format!("{}.{ident}", item.ident),
                    place(path, ident.span()),
                    definition,
                ));
            }
        }
    }

    fn read_type(&mut self, path: &FilePath, name: &syn::Ident, definition: Definition) {
        self.types.push(RustType {
            name: name.to_string(),
            place: place(path, name.span()),
            definition,
            path: Arc::clone(path),
        });
    }

    fn add_function(&mut self, ty: String, name: String, function: Function) {
        self.functions.entry((ty, name)).or_default().push(function);
    }

    fn add_constant(&mut self, path: &FilePath, ty: String, name: &syn::Ident, value: Expr) {
        let key = (ty, name.to_string());
        let found = self.constants.entry(key).or_default();
        found.push((Arc::clone(path), value));
    }

    fn function(&self, key: &(String, String), path: &FilePath) -> Option<&Function> {
        let found = self.functions.get(key)?;
        one(found, path, |function| (&function.path, &function.block))
    }

    /// Which values the type stores: what `validate` accepts, after the clean-up.
    pub fn values(&self, ty: &RustType) -> Result<Reading, Unreadable> {
        self.read_values(ty, &[])
    }

    /// The values of the type next to these in SQL. They show how the code writes an enum.
    pub fn values_beside(&self, ty: &RustType, sql: &Values) -> Result<Reading, Unreadable> {
        let Definition::Ways(ways) = &ty.definition else {
            return self.values(ty);
        };
        let shares = |way: &&Values| {
            let both = way.and(sql);
            way.kind() == sql.kind() && both.none().beyond_missing(&both).is_some()
        };
        let mut near = ways.iter().filter(shares);
        match (near.next(), near.next()) {
            (Some(only), None) => Ok(Reading::exact(only.clone())),
            _ => self.values(ty),
        }
    }

    /// `outer` are the types that are being read already.
    fn read_values(&self, ty: &RustType, outer: &[&str]) -> Result<Reading, Unreadable> {
        let item = match &ty.definition {
            Definition::Struct(item) => item,
            Definition::Given(reading) => return reading.clone(),
            Definition::Checked(field, rules) => return self.validated(ty, field, rules),
            Definition::Constants(values) => return Ok(Reading::exact(values.clone())),
            Definition::Free(values) => {
                return Ok(Reading {
                    values: values.clone(),
                    unread: Some(Unreadable {
                        what: "this type has no rule".to_owned(),
                        place: ty.place.clone(),
                    }),
                    ascii: None,
                });
            }
            Definition::Ways(_) => {
                return Err(Unreadable {
                    what: "cannot tell how the code writes this enum".to_owned(),
                    place: ty.place.clone(),
                });
            }
            Definition::ByHand | Definition::Row { .. } => {
                let what = if ty.is_row() {
                    "this type has fields, and not one value"
                } else {
                    "this type writes its values with code of its own"
                };
                return Err(Unreadable {
                    what: what.to_owned(),
                    place: ty.place.clone(),
                });
            }
            Definition::Enum(item) if is_numbered(item) => return self.numbered(ty, item),
            Definition::Enum(item) => {
                let texts = |name: &str| {
                    self.function(&(ty.name.clone(), name.to_owned()), &ty.path)
                        .and_then(texts_of_variants)
                };
                let (as_str, display) = (texts("as_str"), texts("Display::fmt"));
                let rule = enum_rule(&ty.path, item, as_str.as_ref(), display.as_ref())?;
                return Ok(Reading::exact(Values::Text(rule)));
            }
        };
        let outer = [outer, &[ty.name.as_str()]].concat();
        let base = self.field(ty, item, &outer)?;
        if let Some(nutype) = nutype(item) {
            return self.nutype_values(ty, nutype, base);
        }
        let read = self.made_values(ty, item, &base, &outer)?;
        let is_narrower = read.values.beyond_missing(&base.values).is_some();
        match skipped_check(item) {
            Some((span, what)) if is_narrower => Ok(Reading {
                unread: Some(Unreadable {
                    what: what.to_owned(),
                    place: place(&ty.path, span),
                }),
                ascii: None,
                ..base
            }),
            _ => Ok(read),
        }
    }

    /// What `#[validate(length(max = 20))]` of the crate `validator` lets through.
    fn validated(
        &self,
        ty: &RustType,
        field: &Type,
        rules: &[Meta],
    ) -> Result<Reading, Unreadable> {
        let base = self.held(without_option(field), &ty.name, &ty.path, &[])?;
        let base = base.ok_or_else(|| Unreadable {
            what: "the linter does not know the type of this field".to_owned(),
            place: ty.place.clone(),
        })?;
        let owner = ty.name.split('.').next().unwrap_or_default();
        let reader = Reader::new(self, owner, &ty.path, base.values.clone());
        let tests = rules.iter().map(|rule| {
            let test = reader.validator(rule);
            test.unwrap_or_else(Test::Unread)
        });
        let test = tests.fold(Test::Always, Test::and);
        let values = &base.values;
        checks::reading(&[Step::Must(test)], (values, values), &ty.place)
    }

    /// An enum such as `#[repr(i16)] enum Version { Old = 1, New = 2 }`. The numbers of the
    /// variants and those that `TryFrom` accepts have to agree.
    fn numbered(&self, ty: &RustType, item: &ItemEnum) -> Result<Reading, Unreadable> {
        let reader = Reader::new(self, &ty.name, &ty.path, Values::Number(Amounts::from(0)));
        let mut numbers = BTreeSet::new();
        for (_, number) in item.variants.iter().flat_map(|one| &one.discriminant) {
            numbers.insert(reader.amount(number)?);
        }
        let key = (ty.name.clone(), "TryFrom::try_from".to_owned());
        let accepted = self.function(&key, &ty.path).and_then(matched_numbers);
        if accepted.is_none_or(|accepted| accepted != numbers) {
            let what = "cannot tell that try_from accepts exactly the numbers of the variants";
            return reader.refuse(item.ident.span(), what);
        }
        let numbers = numbers.into_iter().map(Amounts::one);
        let all = numbers.reduce(|all, one| all.or(&one));
        let none = || Amounts::one(0).and(&Amounts::one(1));
        Ok(Reading::exact(Values::Number(all.unwrap_or_else(none))))
    }

    /// What the field of a newtype can hold.
    fn field(
        &self,
        ty: &RustType,
        item: &ItemStruct,
        outer: &[&str],
    ) -> Result<Reading, Unreadable> {
        let field = item.fields.iter().next().filter(|_| item.fields.len() == 1);
        let found = field.map(|field| self.held(&field.ty, &ty.name, &ty.path, outer));
        found.unwrap_or(Ok(None))?.ok_or_else(|| Unreadable {
            what: "this type does not hold one text, whole number or bytes".to_owned(),
            place: place(&ty.path, item.ident.span()),
        })
    }

    /// What a Rust type in the source can hold. Nothing if the linter does not know the type.
    fn held(
        &self,
        ty: &Type,
        owner: &str,
        path: &FilePath,
        outer: &[&str],
    ) -> Result<Option<Reading>, Unreadable> {
        let all = |values: Values| Ok(Some(Reading::exact(values)));
        let ty = match ty {
            Type::Reference(inner) => &*inner.elem,
            other => other,
        };
        if let Type::Array(array) = ty
            && array.elem.to_token_stream().to_string() == "u8"
        {
            let reader = Reader::new(self, owner, path, Values::Bytes(Bytes::any()));
            return all(Values::Bytes(Bytes::length(&Amounts::one(
                reader.amount(&array.len)?,
            ))));
        }
        let name = ty.to_token_stream().to_string().replace(' ', "");
        if name == "Vec<u8>" || name == "[u8]" {
            return all(Values::Bytes(Bytes::any()));
        }
        const TEXTS: &[&str] = &[
            "str",
            "String",
            "Box<str>",
            "Arc<str>",
            "Rc<str>",
            "CompactString",
            "SmolStr",
            "implInto<String>",
            "implAsRef<str>",
            "implToString",
        ];
        let last = name.rsplit("::").next().unwrap_or(&name);
        if TEXTS.contains(&last) || (last.starts_with("Cow<") && last.ends_with("str>")) {
            return all(Values::Text(Rule::any()));
        }
        let lower = last.to_lowercase();
        let number = match lower.strip_prefix("nonzero") {
            None => integer(&lower),
            Some(inner) => {
                integer(inner.trim_matches(['<', '>'])).map(|all| all.and(&Amounts::except(0)))
            }
        };
        if let Some(amounts) = number {
            return all(Values::Number(amounts));
        }
        // A newtype around another one. Two types of one name can hold each other.
        let found: Vec<_> = self.types.iter().filter(|ty| ty.name == last).collect();
        match found[..] {
            [inner] if !outer.contains(&last) => self.read_values(inner, outer).map(Some),
            _ => Ok(None),
        }
    }

    /// The fields that hold a column of a table. If Diesel names the table of some, only those.
    pub fn fields(&self, table: &str, column: &str) -> Vec<Field<'_>> {
        // Asked for each column of the table, and slow for a large project.
        let mut known = self.rows.borrow_mut();
        let rows = known
            .entry((table.to_owned(), self.types.len()))
            .or_insert_with(|| {
                let all = self.types.iter().enumerate();
                let own = all.filter(|(_, ty)| ty.is_row_of(table));
                own.map(|(at, _)| at).collect()
            })
            .clone();
        drop(known);
        let types = rows.iter().filter_map(|at| self.types.get(*at));
        let all: Vec<_> = types.flat_map(|ty| ty.fields(self, column)).collect();
        let has_certain = all.iter().any(|field| field.is_certain);
        all.into_iter()
            .filter(|field| field.is_certain || !has_certain)
            .collect()
    }

    /// The fields that the code calls columns, with the table that it names.
    pub fn columns(&self) -> Vec<(String, Field<'_>)> {
        let of = |ty: &RustType| match &ty.definition {
            Definition::Row {
                table: Some(table),
                columns,
            } => {
                let columns = columns.iter().filter(|one| one.native.is_column);
                let fields = columns.map(|one| Field {
                    name: one.field.clone(),
                    place: one.place.clone(),
                    held: Held::Plain,
                    column: one.name.clone(),
                    native: one.native.clone(),
                    is_certain: true,
                    names_table: true,
                });
                fields.map(|field| (table.clone(), field)).collect()
            }
            Definition::Struct(item) => match ty.table() {
                Some(table) => {
                    let fields = ty.struct_fields(self, item, true).into_iter();
                    let fields = fields.filter(|field| field.native.is_column);
                    fields.map(|field| (table.clone(), field)).collect()
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        self.types.iter().flat_map(of).collect()
    }

    /// What a field holds that a query fills.
    fn native(&self, ty: &Type) -> Native {
        let inner = without_option(ty);
        let is_option = !std::ptr::eq(inner, ty) && !matches!(ty, Type::Reference(_));
        let name = inner.to_token_stream().to_string().replace(' ', "");
        let last = name.rsplit("::").next().unwrap_or(&name);
        let basic = match last {
            "String" => Some(Basic::Text),
            "bool" => Some(Basic::Bool),
            "Vec<u8>" => Some(Basic::Bytes),
            _ => integer(last).map(Basic::Whole),
        };
        // An alias can be an `Option` too.
        let known = [
            "Uuid",
            "DateTime<Utc>",
            "NaiveDateTime",
            "NaiveDate",
            "OffsetDateTime",
        ];
        let is_known = basic.is_some()
            || known.contains(&last)
            || self.types.iter().any(|one| one.name == last);
        Native {
            takes_null: match is_option {
                true => Some(true),
                false => is_known.then_some(false),
            },
            basic,
            is_column: true,
        }
    }

    /// The type of a field in another language.
    fn held_in<'a>(&'a self, holds: &Holds, owner: &RustType) -> Held<'a> {
        let (name, package) = match holds {
            Holds::Named { name, package } => (name.as_str(), package.as_deref()),
            Holds::Plain | Holds::Basic(_) => return Held::Plain,
            Holds::Bool => return Held::Bool,
            Holds::Unclear(why) => return Held::Unclear(why),
        };
        // A folder is a package, and most have its name.
        let is_near = |ty: &RustType| match (self.language, package) {
            (Language::Go, Some(package)) => {
                let folder = ty.path.parent().and_then(Path::file_name);
                folder.is_some_and(|folder| folder == package)
            }
            (Language::TypeScript, Some(PRISMA)) => is_prisma(&ty.path),
            (Language::Go, None) => ty.path.parent() == owner.path.parent(),
            (Language::Java | Language::Kotlin, Some(path)) => *ty.path == *Path::new(path),
            _ => ty.path == owner.path,
        };
        let find = |name: &str| {
            let all: Vec<_> = self.types.iter().filter(|ty| ty.name == name).collect();
            let near: Vec<_> = all.iter().copied().filter(|ty| is_near(ty)).collect();
            match (&all[..], &near[..]) {
                (_, [only]) => Some(*only),
                // A type of another package only counts if its folder has the name of the package.
                ([only], _) if package.is_none() || self.language != Language::Go => Some(*only),
                _ => None,
            }
        };
        // sqlc writes a struct `NullStatus` for a `Status` that can be missing.
        let wrapped = || find(name.strip_prefix("Null")?).filter(|ty| !ty.is_row());
        match find(name) {
            Some(ty) if !ty.is_row() => self.stored(ty),
            _ => wrapped().map_or(
                Held::Unclear("no single type of this name is in these files"),
                |ty| self.stored(ty),
            ),
        }
    }

    /// The type of a field, without `Option`.
    ///
    /// shortcut: a type of another crate with the name of one in these files is taken for it. Read
    /// the `use` lines if that ever happens.
    fn held_by<'a>(&'a self, ty: &Type, owner: &RustType) -> Held<'a> {
        let unknown = Held::Unclear("no single type of this name is in these files");
        let ty = without_option(ty);
        if let Type::Path(path) = ty
            && let Some(last) = path.path.segments.last()
            && last.arguments.is_none()
        {
            if last.ident == "bool" {
                return Held::Bool;
            }
            let types = self.types.iter().filter(|ty| last.ident == ty.name);
            let all: Vec<_> = types.collect();
            // A path such as `other::Status` can lead out of the file.
            let is_near = |ty: &&RustType| path.path.segments.len() == 1 && ty.path == owner.path;
            let near: Vec<_> = all.iter().copied().filter(is_near).collect();
            match (&all[..], &near[..]) {
                ([only], _) | (_, [only]) => return self.stored(only),
                ([], _) => {}
                _ => return unknown,
            }
        }
        match self.held(ty, &owner.name, &owner.path, &[]) {
            Ok(Some(_)) => Held::Plain,
            _ => unknown,
        }
    }

    /// The type of this name, if there is only one and it can be compared. If not, why.
    pub fn named(&self, name: &str) -> Result<&RustType, String> {
        let mut types = self.types.iter().filter(|ty| ty.name == name);
        let (Some(only), None) = (types.next(), types.next()) else {
            return Err(format!("no single type `{name}` is in these files"));
        };
        match self.stored(only) {
            Held::Unclear(_) => Err(format!("{name} writes its texts with code of its own")),
            Held::Type(_) | Held::Plain | Held::Bool => Ok(only),
        }
    }

    /// An enum can write its texts by hand, and not those that its attributes name.
    fn stored<'a>(&'a self, ty: &'a RustType) -> Held<'a> {
        let writes = |name: &str| {
            let key = (ty.name.clone(), name.to_owned());
            let functions = self.functions.get(&key).into_iter().flatten();
            let mut words = functions.map(|function| flat(function.block.to_token_stream()));
            words.any(|words| !words.iter().any(|word| word == "as_str"))
        };
        let by_hand = ["ToSql::to_sql", "Encode::encode", "Encode::encode_by_ref"];
        // `diesel(sql_type = Text)` names no texts, only `DbEnum` does.
        let is_unnamed = |item: &ItemEnum| {
            let attributes = metas(&item.attrs).into_iter();
            let words: Vec<_> = attributes
                .flat_map(|meta| flat(meta.to_token_stream()))
                .collect();
            let has = |wanted: &str| words.iter().any(|word| word == wanted);
            has("sql_type") && !has("DbEnum")
        };
        match &ty.definition {
            Definition::Enum(item) if is_unnamed(item) || by_hand.into_iter().any(writes) => {
                Held::Unclear("the type of this field writes its texts with code of its own")
            }
            Definition::Free(_) => Held::Plain,
            Definition::ByHand => {
                Held::Unclear("the type of this field writes its values with code of its own")
            }
            _ => Held::Type(ty),
        }
    }

    /// What the functions accept that make a value of the type.
    fn made_values(
        &self,
        ty: &RustType,
        item: &ItemStruct,
        base: &Reading,
        outer: &[&str],
    ) -> Result<Reading, Unreadable> {
        let is_only = self
            .types
            .iter()
            .filter(|other| other.name == ty.name)
            .count()
            == 1;
        let own = || {
            self.functions
                .iter()
                .filter(|((owner, _), _)| *owner == ty.name)
                .flat_map(|((_, name), functions)| functions.iter().map(move |f| (name, f)))
                .filter(|(_, function)| is_only || function.path == ty.path)
                .filter(|(_, function)| function.signature.receiver().is_none())
        };
        let mut makers: Vec<&Function> = own()
            .filter(|(_, function)| function.is_public && builds(function, &ty.name))
            .map(|(_, function)| function)
            .collect();
        if makers.is_empty() {
            makers = CONSTRUCTORS
                .iter()
                .find_map(|wanted| own().find(|(name, _)| *name == wanted))
                .map(|(_, function)| function)
                .into_iter()
                .collect();
        }
        if makers.is_empty() {
            // The limits of a number are a rule by themselves, a text has none.
            let what = "cannot find where this type checks its text";
            let is_text = matches!(base.values, Values::Text(_)) && !base.values.is_limited();
            return Ok(Reading {
                values: base.values.clone(),
                unread: base.unread.clone().or_else(|| {
                    is_text.then(|| Unreadable {
                        what: what.to_owned(),
                        place: place(&ty.path, item.ident.span()),
                    })
                }),
                ascii: base.ascii.clone(),
            });
        }
        let readings = makers
            .into_iter()
            .filter_map(|function| self.made_by(ty, function, base, outer).transpose())
            .collect::<Result<Vec<_>, _>>()?;
        let all = readings.into_iter().reduce(Reading::or);
        Ok(all.unwrap_or_else(|| base.clone()))
    }

    /// What one function accepts. Nothing if it makes the type from one that is being read.
    fn made_by(
        &self,
        ty: &RustType,
        function: &Function,
        base: &Reading,
        outer: &[&str],
    ) -> Result<Option<Reading>, Unreadable> {
        let unknown = |what: &str| {
            let place = place(&function.path, function.signature.ident.span());
            Ok(Some(Reading {
                values: base.values.clone(),
                unread: Some(Unreadable {
                    what: what.to_owned(),
                    place,
                }),
                ascii: None,
            }))
        };
        let start = match function.signature.inputs.first() {
            Some(FnArg::Typed(argument)) => {
                let name = last_word(&argument.ty);
                if outer.contains(&name.as_str()) {
                    return Ok(None);
                }
                match self.held(&argument.ty, &ty.name, &function.path, outer)? {
                    Some(start) if start.values.kind() == base.values.kind() => start,
                    _ => return unknown("cannot tell what this function puts into the type"),
                }
            }
            _ => base.clone(),
        };
        let mut reader = Reader::new(self, &ty.name, &function.path, start.values);
        reader.unread = start.unread;
        reader.is_maker = true;
        match reader.follow(function) {
            Ok(()) => reader.finish().map(Some),
            Err(err) => unknown(&err.what),
        }
    }

    /// What `nutype` lets through: the clean-up runs first, then every check.
    fn nutype_values(
        &self,
        ty: &RustType,
        nutype: &Attribute,
        base: Reading,
    ) -> Result<Reading, Unreadable> {
        let mut reader = Reader::new(self, &ty.name, &ty.path, base.values);
        reader.unread = base.unread;
        let options = reader.options(&nutype.meta)?;
        let steps = |name: &str| {
            let steps = options.iter().filter(|option| option.path().is_ident(name));
            steps
                .map(|option| reader.options(option))
                .collect::<Result<Vec<_>, _>>()
        };
        let (clean_ups, checks) = (steps("sanitize")?, steps("validate")?);
        let start = reader.values.clone();
        clean_ups.iter().flatten().for_each(|step| {
            match reader.clean_up(step) {
                Ok(rule) => reader.values = reader.values.and(&Values::Text(rule)),
                // It can undo the steps before it, but not the checks after it.
                Err(err) => {
                    reader.values = start.clone();
                    reader.skip(err);
                }
            }
        });
        checks.iter().flatten().for_each(|step| {
            if let Err(err) = reader.check_step(step) {
                reader.skip(err);
            }
        });
        reader.finish()
    }
}

/// Every variant has a number, and `repr` gives their type.
fn is_numbered(item: &ItemEnum) -> bool {
    let is_repr = |a: &&Attribute| a.path().is_ident("repr");
    let mut reprs = item
        .attrs
        .iter()
        .filter(is_repr)
        .flat_map(|a| options(&a.meta));
    let is_number = |name: Meta| integer(&name.path().to_token_stream().to_string()).is_some();
    reprs.any(is_number) && item.variants.iter().all(|one| one.discriminant.is_some())
}

fn is_err(expr: &Expr) -> bool {
    matches!(expr, Expr::Call(call)
        if matches!(&*call.func, Expr::Path(path) if path.path.is_ident("Err")))
}

/// The numbers in `match value { 1 => Ok(Self::Old), other => Err(...) }`.
fn matched_numbers(function: &Function) -> Option<BTreeSet<i128>> {
    let [Stmt::Expr(Expr::Match(test), None)] = &function.block.stmts[..] else {
        return None;
    };
    if ident(&test.expr) != parameter(function) {
        return None;
    }
    let is_ok = |expr: &Expr| {
        matches!(expr, Expr::Call(call)
            if matches!(&*call.func, Expr::Path(path) if path.path.is_ident("Ok")))
    };
    let (last, arms) = test.arms.split_last()?;
    let is_rest = matches!(last.pat, Pat::Ident(_) | Pat::Wild(_)) && last.guard.is_none();
    if !is_rest || !(is_error(&last.body) || is_err(&last.body)) {
        return None;
    }
    let numbers = arms.iter().map(|arm| match (&arm.pat, &arm.guard) {
        (Pat::Lit(value), None) if is_ok(&arm.body) => match &value.lit {
            Lit::Int(number) => number.base10_parse().ok(),
            _ => None,
        },
        _ => None,
    });
    numbers.collect()
}

/// `as_str` or `Display::fmt` with one text for each variant.
fn texts_of_variants(function: &Function) -> Option<BTreeMap<String, String>> {
    let [Stmt::Expr(Expr::Match(test), None)] = &function.block.stmts[..] else {
        return None;
    };
    if ident(&test.expr)? != "self" {
        return None;
    }
    let texts = test.arms.iter().map(|arm| {
        let name = match &arm.pat {
            Pat::Path(path) if arm.guard.is_none() => last_segment(&path.path),
            _ => return None,
        };
        written_text(&arm.body).map(|text| (name, text))
    });
    texts.collect()
}

/// The text of `"ready"`, `write!(f, "ready")` or `f.write_str("ready")`.
fn written_text(body: &Expr) -> Option<String> {
    match body {
        Expr::Lit(value) => match &value.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        Expr::Macro(call) if call.mac.path.is_ident("write") => {
            let parts = Punctuated::<Expr, Token![,]>::parse_terminated;
            let parts = call.mac.parse_body_with(parts).ok()?;
            let text = written_text(parts.iter().nth(1).filter(|_| parts.len() == 2)?)?;
            (!text.contains(['{', '}'])).then_some(text)
        }
        Expr::MethodCall(call) if call.method == "write_str" => written_text(call.args.first()?),
        _ => None,
    }
}

/// Every token, also inside of brackets.
fn flat(tokens: TokenStream) -> Vec<String> {
    tokens
        .into_iter()
        .flat_map(|token| match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                let mut all = vec![open.to_owned()];
                all.extend(flat(group.stream()));
                all.push(close.to_owned());
                all
            }
            other => vec![other.to_string()],
        })
        .collect()
}

/// Whether the function itself fills the type: `Self(...)`, `Self { ... }` or `map(Self)`.
fn builds(function: &Function, ty: &str) -> bool {
    let words = flat(function.block.to_token_stream());
    words.windows(2).any(|pair| match pair {
        [name, next] => {
            (name == "Self" || name == ty) && matches!(next.as_str(), "(" | "{" | ")" | ",")
        }
        _ => false,
    })
}

/// Whether the code can end the function with a value.
fn returns_value(code: &impl ToTokens) -> bool {
    let words = flat(code.to_token_stream());
    words.windows(2).any(|pair| match pair {
        [name, next] => name == "return" && !matches!(next.as_str(), "Err" | "None"),
        _ => false,
    })
}

/// A way to fill a newtype without the function that checks the value.
fn skipped_check(item: &ItemStruct) -> Option<(Span, &'static str)> {
    let field = item.fields.iter().next()?;
    if matches!(field.vis, Visibility::Public(_)) {
        let what = "this public field takes any value, without the check";
        return Some((item.ident.span(), what));
    }
    let attributes = |name: &str| {
        let own = item.attrs.iter();
        let own = own.map(|attribute| flat(attribute.meta.to_token_stream()));
        own.flatten().any(|word| word == name)
    };
    let is_open = attributes("Deserialize") && !attributes("try_from") && !attributes("from");
    let what = "Deserialize fills this type without the check, use #[serde(try_from = \"...\")]";
    is_open.then(|| (item.ident.span(), what))
}

fn without_option(ty: &Type) -> &Type {
    let inner = match ty {
        Type::Reference(inner) => Some(&*inner.elem),
        Type::Path(path) => path.path.segments.last().and_then(|last| {
            let PathArguments::AngleBracketed(arguments) = &last.arguments else {
                return None;
            };
            match arguments.args.first() {
                Some(GenericArgument::Type(inner)) if last.ident == "Option" => Some(inner),
                _ => None,
            }
        }),
        _ => None,
    };
    inner.map_or(ty, without_option)
}

fn last_word(ty: &Type) -> String {
    match ty {
        Type::Reference(inner) => last_word(&inner.elem),
        Type::Path(path) => last_segment(&path.path),
        _ => String::new(),
    }
}

fn nutype(item: &ItemStruct) -> Option<&Attribute> {
    item.attrs
        .iter()
        .find(|attribute| last_segment(attribute.path()) == "nutype")
}

/// The limits of a built-in whole number.
fn integer(name: &str) -> Option<Amounts> {
    let (signed, bits) = match name.split_at_checked(1)? {
        ("i", bits) => (true, bits),
        ("u", bits) => (false, bits),
        _ => return None,
    };
    let bits: u32 = match bits {
        "size" => 64,
        "8" | "16" | "32" | "64" => bits.parse().ok()?,
        _ => return None,
    };
    let half = 1_i128 << (bits - 1);
    Some(Amounts::new([if signed {
        (-half, half - 1)
    } else {
        (0, half * 2 - 1)
    }]))
}

/// Where a newtype can check its text, in the order of preference.
const CONSTRUCTORS: &[&str] = &[
    "from_str",
    "try_from",
    "try_from_string",
    "try_new",
    "new",
    "parse",
];

/// The name for the function of a trait that makes a type from a text.
fn conversion(path: &SynPath) -> Option<&'static str> {
    let last = path.segments.last()?;
    let from = last
        .arguments
        .to_token_stream()
        .to_string()
        .replace(' ', "");
    match last.ident.to_string().as_str() {
        "FromStr" => Some("from_str"),
        "TryFrom" if from.ends_with("str>") => Some("try_from"),
        "TryFrom" if from.ends_with("String>") => Some("try_from_string"),
        _ => None,
    }
}

fn function_key(ty: &str, path: &SynPath) -> (String, String) {
    let names: Vec<_> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    match &names[..] {
        [.., owner, name] if owner != "Self" => (owner.clone(), name.clone()),
        [.., name] => (ty.to_owned(), name.clone()),
        [] => (ty.to_owned(), String::new()),
    }
}

/// The attributes, also those inside of `cfg_attr`.
fn metas(attributes: &[Attribute]) -> Vec<Meta> {
    fn open(meta: &Meta) -> Vec<Meta> {
        if !meta.path().is_ident("cfg_attr") {
            return vec![meta.clone()];
        }
        let inner = options(meta);
        let is_test = inner.first().is_some_and(|c| c.path().is_ident("test"));
        let used = inner.iter().skip(1).filter(|_| !is_test);
        used.flat_map(open).collect()
    }
    attributes.iter().flat_map(|one| open(&one.meta)).collect()
}

/// What is inside the brackets of an attribute.
fn options(meta: &Meta) -> Vec<Meta> {
    let Meta::List(list) = meta else {
        return Vec::new();
    };
    let inner = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
    inner.into_iter().flatten().collect()
}

/// How a library names the variants of an enum.
struct Naming {
    library: &'static str,
    /// The attribute and its option for the style of all names. Some attributes have no options.
    style: &'static [(&'static str, &'static str)],
    /// The same for the name of one variant, in the order of preference.
    own: &'static [(&'static str, &'static str)],
    default_style: &'static str,
    /// Libraries that write to the database are used with this derive alone.
    derive: Option<&'static str>,
}

const NAMINGS: &[Naming] = &[
    Naming {
        library: "sqlx",
        style: &[("sqlx", "rename_all")],
        own: &[("sqlx", "rename")],
        default_style: "verbatim",
        derive: Some("sqlx::Type"),
    },
    // Version 2 of diesel-derive-enum, and version 3 with `db_enum`.
    Naming {
        library: "diesel",
        style: &[("DbValueStyle", ""), ("db_enum", "value_style")],
        own: &[("db_rename", ""), ("db_enum", "rename")],
        default_style: "snake_case",
        derive: Some("DbEnum"),
    },
    Naming {
        library: "strum",
        style: &[("strum", "serialize_all")],
        own: &[("strum", "to_string"), ("strum", "serialize")],
        default_style: "verbatim",
        derive: None,
    },
    Naming {
        library: "serde",
        style: &[("serde", "rename_all")],
        own: &[("serde", "rename")],
        default_style: "verbatim",
        derive: None,
    },
];

impl Naming {
    fn is_used(&self, item: &ItemEnum) -> bool {
        let has = |attributes: &[Attribute], wanted: &[(&str, &str)]| {
            wanted.iter().any(|one| !found(attributes, *one).is_empty())
        };
        let is_derived = |wanted: &str| {
            metas(&item.attrs).iter().any(|meta| {
                let is_wanted = |one: &Meta| {
                    let path = one.path().to_token_stream().to_string().replace(' ', "");
                    path == wanted || path.ends_with(&format!("::{wanted}"))
                };
                meta.path().is_ident(self.library)
                    || (meta.path().is_ident("derive") && options(meta).iter().any(is_wanted))
            })
        };
        has(&item.attrs, self.style)
            || item.variants.iter().any(|one| has(&one.attrs, self.own))
            || self.derive.is_some_and(is_derived)
    }

    /// The text of each variant.
    fn words(&self, item: &ItemEnum) -> Result<Vec<String>, (Span, String)> {
        let text = |attributes: &[Attribute], wanted: &[(&str, &str)]| {
            let options = wanted.iter().map(|one| found(attributes, *one));
            let options = options.into_iter().find(|options| !options.is_empty());
            let mut texts = options.iter().flatten().map(|option| {
                let what = "cannot tell the text from this option".to_owned();
                literal(option).ok_or((option.span(), what))
            });
            let Some(first) = texts.next().transpose()? else {
                return Ok(None);
            };
            // Several names, or one for each `cfg_attr`.
            match texts.find(|other| other.as_ref().ok() != Some(&first)) {
                Some(_) => Err((item.ident.span(), "this has several texts".to_owned())),
                None => Ok(Some(first)),
            }
        };
        if self.library == "sqlx" && metas(&item.attrs).iter().any(|m| m.path().is_ident("repr")) {
            let what = "sqlx stores an enum with repr as a number".to_owned();
            return Err((item.ident.span(), what));
        }
        let style = text(&item.attrs, self.style)?;
        let style = style.as_deref().unwrap_or(self.default_style);
        let words = used_variants(item).map(|variant| {
            let own = text(&variant.attrs, self.own)?;
            own.or_else(|| styled(&variant.ident.to_string(), style))
                .ok_or_else(|| {
                    let what = "cannot tell the text of this variant, name it with rename";
                    (variant.span(), what.to_owned())
                })
        });
        words.collect()
    }
}

/// The options with this name, such as `("sqlx", "rename_all")`.
fn found(attributes: &[Attribute], (attribute, option): (&str, &str)) -> Vec<Meta> {
    let outer = metas(attributes)
        .into_iter()
        .filter(|meta| meta.path().is_ident(attribute));
    if option.is_empty() {
        return outer.collect();
    }
    let inner = outer.flat_map(|meta| options(&meta));
    inner.filter(|one| one.path().is_ident(option)).collect()
}

/// The text of `name = "text"`. Other forms, such as `rename(serialize = "...")`, have no one text.
fn literal(option: &Meta) -> Option<String> {
    let Meta::NameValue(pair) = option else {
        return None;
    };
    match &pair.value {
        Expr::Lit(value) => match &value.lit {
            Lit::Str(text) => Some(text.value()),
            _ => None,
        },
        _ => None,
    }
}

fn used_variants(item: &ItemEnum) -> impl Iterator<Item = &syn::Variant> {
    let variants = item.variants.iter();
    variants.filter(|variant| !is_test(&variant.attrs))
}

/// The texts of an enum. `sqlx` and Diesel write to the database, so they decide. Without them,
/// `as_str`, `strum` and `serde` must agree, and `serde` alone only shows what JSON gets. `Display`
/// can be for people, so it only counts next to a `serde` that agrees.
fn enum_rule(
    path: &FilePath,
    item: &ItemEnum,
    texts: Option<&BTreeMap<String, String>>,
    display: Option<&BTreeMap<String, String>>,
) -> Result<Rule, Unreadable> {
    let refuse = |(span, what): (Span, String)| Unreadable {
        what,
        place: place(path, span),
    };
    if let Some(variant) = used_variants(item).find(|variant| !variant.fields.is_empty()) {
        let what = "a variant with fields is not one text".to_owned();
        return Err(refuse((variant.span(), what)));
    }
    let named = |is_database: bool| {
        NAMINGS
            .iter()
            .filter(|naming| naming.derive.is_some() == is_database && naming.is_used(item))
            .map(|naming| Ok((naming.library, naming.words(item).map_err(refuse)?)))
            .collect::<Result<Vec<_>, Unreadable>>()
    };
    let written = |name: &'static str, texts: &BTreeMap<String, String>| {
        let words = used_variants(item).map(|variant| {
            let what = format!("{name} has no text for this variant");
            let text = texts.get(&variant.ident.to_string()).cloned();
            text.ok_or_else(|| refuse((variant.span(), what)))
        });
        Ok((name, words.collect::<Result<Vec<_>, _>>()?))
    };
    let mut sources = named(true)?;
    if sources.is_empty() {
        sources.extend(texts.map(|texts| written("as_str", texts)).transpose()?);
        sources.extend(named(false)?);
        if let (Some(texts), [("serde", _)]) = (display, &sources[..]) {
            sources.push(written("Display", texts)?);
        }
    }
    let (library, words) = match &sources[..] {
        [] => {
            let what = "cannot tell the texts of this enum, name them with sqlx, strum or as_str";
            return Err(refuse((item.ident.span(), what.to_owned())));
        }
        [("serde", words)] => {
            let example = words.first().map_or("", String::as_str);
            let what = format!(
                "only serde names this enum, such as `{example}`, and that is for JSON. Name it \
                 with sqlx, strum or as_str"
            );
            return Err(refuse((item.ident.span(), what)));
        }
        [first, ..] => first,
    };
    for (other, others) in sources.iter().skip(1) {
        let mut pairs = used_variants(item).zip(words.iter().zip(others));
        if let Some((variant, (one, two))) = pairs.find(|(_, (one, two))| one != two) {
            let what = format!("{library} gives `{one}`, {other} gives `{two}`");
            return Err(refuse((variant.span(), what)));
        }
    }
    Ok(Rule::listed(words.clone()))
}

/// The name of a variant in the style of `rename_all`.
fn styled(name: &str, style: &str) -> Option<String> {
    let letters = name.chars().filter(|c| !c.is_ascii_digit());
    let capitals: Vec<bool> = letters.map(|c| c.is_ascii_uppercase()).collect();
    // The libraries do not agree where the words of a name like `HTTPError` or `A1B` begin.
    let is_clear = name.is_ascii()
        && !name.contains('_')
        && !capitals.windows(2).any(|pair| pair == [true, true]);
    let split = |separator: char| {
        name.char_indices().fold(String::new(), |mut out, (at, c)| {
            if at > 0 && c.is_ascii_uppercase() {
                out.push(separator);
            }
            out.push(c.to_ascii_lowercase());
            out
        })
    };
    match style {
        "lowercase" => Some(name.to_lowercase()),
        "UPPERCASE" => Some(name.to_uppercase()),
        "verbatim" | "verbatimcase" => Some(name.to_owned()),
        "PascalCase" if is_clear => Some(name.to_owned()),
        "camelCase" if is_clear => Some(
            name.chars()
                .take(1)
                .map(|c| c.to_ascii_lowercase())
                .chain(name.chars().skip(1))
                .collect(),
        ),
        "snake_case" if is_clear => Some(split('_')),
        "kebab-case" if is_clear => Some(split('-')),
        "SCREAMING_SNAKE_CASE" if is_clear => Some(split('_').to_uppercase()),
        "SCREAMING-KEBAB-CASE" if is_clear => Some(split('-').to_uppercase()),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name {
    /// The value itself: a text, a number or bytes.
    Value,
    /// The characters of the text. After `next()`, all but the first.
    Chars {
        rest: bool,
    },
    /// The characters after a test that read all of them.
    NoChars,
    First,
    Length,
    ByteLength,
    /// A part of the text, around the first `at`.
    Part {
        at: char,
        is_before: bool,
    },
}

/// Follows a function: every way to `Err` is a condition that the value must not meet.
///
/// A step that cannot be read is skipped. It can only refuse more values, so the type still accepts
/// no more than `values`.
struct Reader<'a> {
    source: &'a Crate,
    ty: &'a str,
    path: &'a FilePath,
    names: BTreeMap<String, Name>,
    values: Values,
    unread: Option<Unreadable>,
    /// Lengths in bytes. They are lengths in characters only if every character is ASCII.
    byte_lengths: Vec<(Rule, Span)>,
    /// The function returns the type and not only an answer.
    is_maker: bool,
    in_either: bool,
    /// The functions on the way here. One that calls itself has no end.
    open: Vec<&'a Function>,
}

impl<'a> Reader<'a> {
    fn new(source: &'a Crate, ty: &'a str, path: &'a FilePath, values: Values) -> Self {
        Self {
            source,
            ty,
            path,
            names: BTreeMap::new(),
            values,
            unread: None,
            byte_lengths: Vec::new(),
            is_maker: false,
            in_either: false,
            open: Vec::new(),
        }
    }

    fn refuse<T>(&self, span: Span, what: &str) -> Result<T, Unreadable> {
        Err(Unreadable {
            what: what.to_owned(),
            place: place(self.path, span),
        })
    }

    fn skip(&mut self, err: Unreadable) {
        self.unread.get_or_insert(err);
    }

    fn add(&mut self, more: &Values) {
        self.values = self.values.and(more);
    }

    fn options(&self, attribute: &Meta) -> Result<Punctuated<Meta, Token![,]>, Unreadable> {
        let Meta::List(list) = attribute else {
            return self.refuse(attribute.span(), "cannot read these options");
        };
        list.parse_args_with(Punctuated::parse_terminated)
            .or_else(|err| self.refuse(err.span(), "cannot read these options"))
    }

    fn finish(mut self) -> Result<Reading, Unreadable> {
        let lengths = std::mem::take(&mut self.byte_lengths);
        let mut ascii = None;
        if let Some((_, span)) = lengths.first() {
            let span = *span;
            let all = lengths.iter().fold(self.values.clone(), |all, (rule, _)| {
                all.and(&Values::Text(rule.clone()))
            });
            if matches!(&all, Values::Text(rule) if rule.is_ascii()) {
                self.values = all;
            } else {
                ascii = self.unread.is_none().then(|| all.and(&Values::ascii()));
                // A text never has more characters than bytes.
                lengths.iter().for_each(|(rule, _)| {
                    self.add(&Values::Text(rule.without_shortest()));
                });
                let what = "this counts bytes, SQL counts characters";
                let place = place(self.path, span);
                self.skip(Unreadable {
                    what: what.to_owned(),
                    place,
                });
            }
        }
        Ok(Reading {
            values: self.values,
            unread: self.unread,
            ascii,
        })
    }

    /// What a clean-up step of `nutype` leaves unchanged.
    fn clean_up(&self, step: &Meta) -> Result<Rule, Unreadable> {
        let name = step.path().to_token_stream().to_string();
        if let Some(rule) = clean_method(&name) {
            return Ok(rule);
        }
        let function = match step {
            Meta::NameValue(pair) if name == "with" => match &pair.value {
                Expr::Path(path) => self.called(&path.path),
                _ => None,
            },
            _ => None,
        };
        // A clean-up function that only calls methods such as `to_ascii_lowercase`.
        let rule = function.and_then(|function| match &function.block.stmts[..] {
            [Stmt::Expr(body, None)] => {
                let argument = parameter(function)?;
                clean(body, &|expr| {
                    ident(expr).is_some_and(|name| name == argument)
                })
            }
            [Stmt::Local(first), Stmt::Expr(Expr::If(test), None)] => {
                self.one_spelling(&parameter(function)?, first, test)
            }
            _ => None,
        });
        rule.map_or_else(
            || self.refuse(step.span(), "cannot tell what this function changes"),
            Ok,
        )
    }

    /// `let s = s.trim(); if s.eq_ignore_ascii_case(WORD) { WORD.into() } else { s.into() }`
    fn one_spelling(&self, argument: &str, first: &syn::Local, test: &syn::ExprIf) -> Option<Rule> {
        let is = |expr: &Expr, wanted: &str| ident(strip(expr)).is_some_and(|name| name == wanted);
        let copied = |block: &Block| match &block.stmts[..] {
            [Stmt::Expr(Expr::MethodCall(call), None)]
                if COPIES.contains(&call.method.to_string().as_str()) =>
            {
                Some((*call.receiver).clone())
            }
            _ => None,
        };
        let (Pat::Ident(name), Some(init)) = (&first.pat, &first.init) else {
            return None;
        };
        let name = name.ident.to_string();
        let cleaned = clean(&init.expr, &|expr| is(expr, argument))?;
        let word = match &*test.cond {
            Expr::MethodCall(call)
                if call.method == "eq_ignore_ascii_case" && is(&call.receiver, &name) =>
            {
                self.literal_text(call.args.first()?)?
            }
            _ => return None,
        };
        let Some((_, otherwise)) = &test.else_branch else {
            return None;
        };
        let Expr::Block(otherwise) = &**otherwise else {
            return None;
        };
        let is_word = self.literal_text(&copied(&test.then_branch)?)? == word;
        if !is_word || !is(&copied(&otherwise.block)?, &name) {
            return None;
        }
        let pattern = word.chars().fold("^".to_owned(), |pattern, c| {
            let code = |c: char| format!("\\x{{{:x}}}", u32::from(c));
            pattern
                + &format!(
                    "[{}{}]",
                    code(c.to_ascii_lowercase()),
                    code(c.to_ascii_uppercase())
                )
        }) + "$";
        let pattern = Pattern::new(&regex_syntax::parse(&pattern).ok()?)?;
        let other = Rule::pattern(pattern, false).or(&Rule::listed([word]));
        Some(cleaned.and(&other))
    }

    /// A check of `nutype`.
    fn check_step(&mut self, step: &Meta) -> Result<(), Unreadable> {
        let name = step.path().to_token_stream().to_string();
        let value = match step {
            Meta::NameValue(pair) => Some(&pair.value),
            _ => None,
        };
        let more = match (name.as_str(), value, &self.values) {
            ("error", _, _) => return Ok(()),
            ("not_empty", None, Values::Text(_)) => Values::Text(Rule::length(1, None)),
            ("len_char_min", Some(value), Values::Text(_)) => {
                Values::Text(Rule::length(self.number(value)?, None))
            }
            ("len_char_max", Some(value), Values::Text(_)) => {
                Values::Text(Rule::length(0, Some(self.number(value)?)))
            }
            ("regex", Some(value), Values::Text(_)) => Values::Text(self.regex(value, true)?),
            ("greater", Some(value), Values::Number(_)) => {
                Values::Number(Amounts::from(self.amount(value)?.saturating_add(1)))
            }
            ("greater_or_equal", Some(value), Values::Number(_)) => {
                Values::Number(Amounts::from(self.amount(value)?))
            }
            ("less", Some(value), Values::Number(_)) => {
                Values::Number(Amounts::to(self.amount(value)?.saturating_sub(1)))
            }
            ("less_or_equal", Some(value), Values::Number(_)) => {
                Values::Number(Amounts::to(self.amount(value)?))
            }
            ("predicate", Some(Expr::Closure(test)), _) => {
                let argument = test.inputs.first().and_then(|pattern| match pattern {
                    Pat::Ident(name) => Some(name.ident.to_string()),
                    _ => None,
                });
                let Some(argument) = argument else {
                    return self.refuse(step.span(), "cannot read this step");
                };
                self.names.insert(argument.clone(), Name::Value);
                let more = self.condition(&test.body, true);
                self.names.remove(&argument);
                more
            }
            ("with", Some(Expr::Path(function)), _) => {
                let reading = self.validate(&function.path)?;
                self.take(reading);
                return Ok(());
            }
            _ => return self.refuse(step.span(), "cannot read this step"),
        };
        self.add(&more);
        Ok(())
    }

    fn take(&mut self, reading: Reading) {
        self.add(&reading.values);
        if let Some(err) = reading.unread {
            self.skip(err);
        }
    }

    /// The function behind a path: of this type, of another type, or a free one.
    fn called(&self, path: &SynPath) -> Option<&'a Function> {
        let key = function_key(self.ty, path);
        let free = || {
            let is_type = |name: &String| name.starts_with(|c: char| c.is_uppercase());
            let is_free = path.segments.len() == 1 || !is_type(&key.0);
            let key = (String::new(), key.1.clone());
            is_free
                .then(|| self.source.function(&key, self.path))
                .flatten()
        };
        self.source.function(&key, self.path).or_else(free)
    }

    /// What a function accepts that answers with `Ok` or `Err`.
    fn validate(&self, path: &SynPath) -> Result<Reading, Unreadable> {
        self.inside_of(path, |reader, function| reader.follow(function))
    }

    /// The values for which a function gives this answer, or more if a part cannot be read.
    fn answered(&self, path: &SynPath, answer: bool) -> Result<Reading, Unreadable> {
        self.inside_of(path, |reader, function| {
            let (Some(name), [Stmt::Expr(body, None)]) =
                (parameter(function), &function.block.stmts[..])
            else {
                let name = function.signature.ident.span();
                return reader.refuse(name, "cannot read this function");
            };
            reader.names.insert(name, Name::Value);
            reader.in_either = self.in_either;
            reader.check(body, answer);
            Ok(())
        })
    }

    fn inside_of(
        &self,
        path: &SynPath,
        read: impl FnOnce(&mut Reader<'_>, &Function) -> Result<(), Unreadable>,
    ) -> Result<Reading, Unreadable> {
        let Some(function) = self.called(path) else {
            let name = path.to_token_stream().to_string().replace(' ', "");
            return self.refuse(path.span(), &format!("cannot find one function {name}"));
        };
        if self.open.iter().any(|open| std::ptr::eq(*open, function)) {
            return self.refuse(path.span(), "this function calls itself");
        }
        let owner = function_key(self.ty, path).0;
        let mut reader = Reader::new(self.source, &owner, &function.path, self.values.all());
        reader.open.clone_from(&self.open);
        reader.open.push(function);
        read(&mut reader, function)?;
        reader.finish()
    }

    fn follow(&mut self, function: &Function) -> Result<(), Unreadable> {
        if let Some(name) = parameter(function) {
            self.names.insert(name, Name::Value);
        }
        let is_mutable = function.signature.inputs.iter().any(|argument| {
            matches!(argument, FnArg::Typed(argument)
                if matches!(&*argument.pat, Pat::Ident(name) if name.mutability.is_some()))
        });
        let Some((last, steps)) = function.block.stmts.split_last() else {
            return self.refuse(function.signature.ident.span(), "cannot read this function");
        };
        for step in steps {
            let Err(err) = self.step(step) else { continue };
            if is_mutable || returns_value(step) {
                // A check changes nothing, so what it refused before this step stays refused.
                if self.is_maker || is_mutable {
                    return Err(err);
                }
                self.skip(err);
                return Ok(());
            }
            self.forget(step);
            self.skip(err);
        }
        match last {
            Stmt::Expr(value, _) => self.answer(value),
            Stmt::Macro(_) | Stmt::Local(_) | Stmt::Item(_) => {
                self.refuse(last.span(), "cannot read this line")
            }
        }
    }

    /// The names in the pattern get another meaning.
    fn shadow(&mut self, pattern: &Pat) {
        flat(pattern.to_token_stream()).iter().for_each(|name| {
            self.names.remove(name);
        });
    }

    /// Names that a skipped step can have changed.
    fn forget(&mut self, step: &impl ToTokens) {
        let words = flat(step.to_token_stream());
        self.names
            .retain(|name, kind| *kind == Name::Value || !words.contains(name));
    }

    fn step(&mut self, statement: &Stmt) -> Result<(), Unreadable> {
        match statement {
            Stmt::Local(local) => {
                let Some(init) = &local.init else {
                    return Ok(());
                };
                match (&local.pat, &init.diverge) {
                    // let Some(first) = chars.next() else { return Err(...) };
                    (Pat::TupleStruct(some), Some((_, otherwise)))
                        if last_segment(&some.path) == "Some" && is_error(otherwise) =>
                    {
                        match some.elems.first() {
                            Some(Pat::Tuple(parts)) => self.take_parts(parts, &init.expr),
                            name => self.take_first(name, &init.expr),
                        }
                    }
                    (_, None) => self.name_value(&local.pat, &init.expr),
                    _ => {
                        self.forget(&init.expr);
                        self.shadow(&local.pat);
                        self.refuse(local.span(), "cannot read this line")
                    }
                }
            }
            Stmt::Expr(Expr::If(test), _) => {
                if test.else_branch.is_some() || !ends_with_error(&test.then_branch) {
                    return self
                        .refuse(test.span(), "only `if ... { return Err(...) }` can be read");
                }
                self.check(&test.cond, false);
                Ok(())
            }
            Stmt::Expr(Expr::Try(call), _) => self.call(&call.expr),
            Stmt::Macro(item) => self.assertion(&item.mac),
            Stmt::Expr(Expr::Macro(item), _) => self.assertion(&item.mac),
            Stmt::Item(_) => Ok(()),
            other => self.refuse(other.span(), "cannot read this line"),
        }
    }

    /// `ensure!(condition, ...)` and `assert!(condition)`.
    fn assertion(&mut self, item: &syn::Macro) -> Result<(), Unreadable> {
        let condition = split_commas(item.tokens.clone()).into_iter().next();
        let condition = condition.and_then(|tokens| syn::parse2::<Expr>(tokens).ok());
        match (last_segment(&item.path).as_str(), condition) {
            ("ensure" | "assert", Some(condition)) => {
                self.check(&condition, true);
                Ok(())
            }
            _ => self.refuse(item.span(), "cannot read this line"),
        }
    }

    /// What a clean-up such as `s.trim()` makes of the text.
    fn cleaned(&self, value: &Expr) -> Option<Result<Rule, Unreadable>> {
        let rule = clean(value, &|expr| self.is_value(expr))?;
        if !self.is_maker || !matches!(self.values, Values::Text(_)) {
            return None;
        }
        let is_checked = self.values.is_limited() || self.unread.is_some();
        Some(if is_checked || !self.byte_lengths.is_empty() {
            self.refuse(value.span(), "this changes a text after a check")
        } else {
            Ok(rule)
        })
    }

    /// `let name = ...;`
    fn name_value(&mut self, name: &Pat, value: &Expr) -> Result<(), Unreadable> {
        let name = match name {
            Pat::Ident(name) => name.ident.to_string(),
            Pat::Type(typed) => return self.name_value(&typed.pat, value),
            other => {
                self.shadow(other);
                String::new()
            }
        };
        let known = if self.is_text_method(value, "chars") {
            Some(Name::Chars { rest: false })
        } else if self.is_length(value) {
            Some(Name::Length)
        } else if self.is_byte_length(value) {
            Some(Name::ByteLength)
        } else if self.is_value(value) {
            Some(Name::Value)
        } else {
            None
        };
        if known.is_none() {
            if let Some(rule) = self.cleaned(value) {
                // From here on, the function is about the cleaned text.
                self.values = Values::Text(rule?);
                self.names.clear();
                self.names.insert(name, Name::Value);
                return Ok(());
            }
            self.names.remove(&name);
        }
        if let Some(known) = known {
            self.names.insert(name, known);
            return Ok(());
        }
        if let Expr::Try(call) = value {
            return self.call(&call.expr);
        }
        self.forget(value);
        // Without a way out, a name alone refuses nothing. Its use can be refused later.
        let words = flat(value.to_token_stream());
        let is_exit =
            |word: &String| matches!(word.as_str(), "?" | "return" | "unwrap" | "expect" | "!");
        if words.iter().any(is_exit) && !matches!(value, Expr::Closure(_)) {
            return self.refuse(value.span(), "cannot read this value");
        }
        Ok(())
    }

    /// Another function that checks the same value.
    fn call(&mut self, value: &Expr) -> Result<(), Unreadable> {
        match value {
            Expr::MethodCall(call) if call.method == "map_err" => self.call(&call.receiver),
            Expr::Call(ExprCall { func, args, .. }) => match &**func {
                Expr::Path(function)
                    if args.len() == 1 && args.iter().all(|a| self.is_value(a)) =>
                {
                    let reading = self.validate(&function.path)?;
                    self.take(reading);
                    Ok(())
                }
                Expr::Path(function) if args.len() == 1 => {
                    let part = args.first().and_then(|part| match self.name(strip(part)) {
                        Some(Name::Part { at, is_before }) => Some((at, is_before)),
                        _ => None,
                    });
                    let Some(part) = part else {
                        return self.refuse(value.span(), "cannot read this result");
                    };
                    let reading = self.validate(&function.path)?;
                    let more = self.part_reading(part, reading, value.span())?;
                    self.add(&more);
                    Ok(())
                }
                _ => self.refuse(value.span(), "cannot read this result"),
            },
            _ => self.refuse(value.span(), "cannot read this result"),
        }
    }

    /// The last line: `Ok(())`, the value in its type, or the answer of another function.
    fn answer(&mut self, value: &Expr) -> Result<(), Unreadable> {
        match value {
            Expr::Return(value) => match &value.expr {
                Some(value) => self.answer(value),
                None => self.refuse(value.span(), "cannot read this result"),
            },
            // if ... { Ok(...) } else { Err(...) }
            Expr::If(test) => {
                let otherwise = test.else_branch.as_ref().map(|(_, otherwise)| &**otherwise);
                let (good, answer) = match otherwise {
                    Some(Expr::Block(other)) if ends_with_error(&other.block) => {
                        (last_expr(&test.then_branch), true)
                    }
                    Some(Expr::Block(other)) if ends_with_error(&test.then_branch) => {
                        (last_expr(&other.block), false)
                    }
                    _ => (None, true),
                };
                let Some(good) = good else {
                    return self.unknown_answer(value);
                };
                self.check(&test.cond, answer);
                self.answer(good)
            }
            // match s.chars().count() { 1..=20 => Ok(...), _ => Err(...) }
            Expr::Match(test) => {
                let [first, last] = &test.arms[..] else {
                    return self.unknown_answer(value);
                };
                let is_clear = first.guard.is_none() && matches!(last.pat, Pat::Wild(_));
                let (good, answer) = match (is_refusal(&first.body), is_refusal(&last.body)) {
                    (false, true) if is_clear => (&first.body, true),
                    (true, false) if is_clear => (&last.body, false),
                    _ => return self.unknown_answer(value),
                };
                let (subject, pattern) = (&test.expr, &first.pat);
                let condition =
                    syn::parse_quote_spanned!(test.span() => matches!(#subject, #pattern));
                self.check(&condition, answer);
                self.shadow(pattern);
                self.answer(good)
            }
            // condition.then_some(Self(value)).ok_or(...)
            Expr::MethodCall(call) => match (call.method.to_string().as_str(), call.args.first()) {
                ("ok_or" | "ok_or_else", _) => self.answer(&call.receiver),
                ("then_some", Some(good)) => {
                    self.check(&call.receiver, true);
                    self.wrapped(good)
                }
                ("then", Some(Expr::Closure(good))) => {
                    self.check(&call.receiver, true);
                    self.wrapped(&good.body)
                }
                ("map_err", _) => self.answer(&call.receiver),
                _ => self.unknown_answer(value),
            },
            Expr::Call(call) => match (&*call.func, call.args.first()) {
                (Expr::Path(function), Some(good))
                    if function.path.is_ident("Ok") || function.path.is_ident("Some") =>
                {
                    self.wrapped(good)
                }
                _ if self.is_maker => self.wrapped(value),
                _ => self.call(value).or_else(|_err| self.unknown_answer(value)),
            },
            _ if self.is_maker => self.wrapped(value),
            _ => self.unknown_answer(value),
        }
    }

    fn unknown_answer(&mut self, value: &Expr) -> Result<(), Unreadable> {
        let refused = self.refuse(value.span(), "cannot read this result");
        match refused {
            // An answer refuses values, but it changes none.
            Err(err) if !self.is_maker => {
                self.skip(err);
                Ok(())
            }
            other => other,
        }
    }

    /// The value in its type, as it came in. What an answer holds does not matter.
    fn wrapped(&mut self, value: &Expr) -> Result<(), Unreadable> {
        if !self.is_maker || self.is_unchanged(value) {
            return Ok(());
        }
        if let Some(only) = self.fixed(value) {
            self.values = only;
            return Ok(());
        }
        if let Some(rule) = self.inside(value).and_then(|inside| self.cleaned(inside)) {
            self.values = Values::Text(rule?);
            return Ok(());
        }
        self.refuse(value.span(), "cannot tell if this changes the value")
    }

    /// The inside of `Self(...)` or `Self { field: ... }`.
    fn inside<'e>(&self, value: &'e Expr) -> Option<&'e Expr> {
        let is_type = |path: &SynPath| path.is_ident("Self") || path.is_ident(self.ty);
        match value {
            Expr::Call(call) if call.args.len() == 1 => match &*call.func {
                Expr::Path(function) if is_type(&function.path) => call.args.first(),
                _ => None,
            },
            Expr::Struct(item) if item.fields.len() == 1 && is_type(&item.path) => {
                item.fields.first().map(|field| &field.expr)
            }
            _ => None,
        }
    }

    /// The type around the value as it came in: `Self(s.to_owned())`.
    fn is_unchanged(&self, value: &Expr) -> bool {
        if let Some(inside) = self.inside(value) {
            return self.is_unchanged(inside);
        }
        match value {
            Expr::MethodCall(call) => {
                COPIES.contains(&call.method.to_string().as_str()) && self.is_value(&call.receiver)
            }
            Expr::Call(call) => {
                matches!(&*call.func, Expr::Path(function)
                    if function.path.to_token_stream().to_string() == "String :: from")
                    && call.args.iter().all(|value| self.is_value(value))
            }
            _ => self.is_value(value),
        }
    }

    /// A value that is written in the code, for example in `default()`.
    fn fixed(&self, value: &Expr) -> Option<Values> {
        let inside = self.inside(value)?;
        let inside = match inside {
            Expr::MethodCall(call) if COPIES.contains(&call.method.to_string().as_str()) => {
                &call.receiver
            }
            Expr::Call(call) => call.args.first()?,
            other => other,
        };
        match &self.values {
            Values::Text(_) => Some(Values::Text(Rule::listed([self.literal_text(inside)?]))),
            Values::Number(_) => Some(Values::Number(Amounts::one(self.amount(inside).ok()?))),
            Values::Bytes(_) => None,
        }
    }

    /// `let Some((before, after)) = s.split_once('@') else { ... }`
    fn take_parts(&mut self, parts: &syn::PatTuple, value: &Expr) -> Result<(), Unreadable> {
        let at = match value {
            Expr::MethodCall(call)
                if call.method == "split_once" && self.is_text(&call.receiver) =>
            {
                call.args.first().and_then(|at| self.separator(at))
            }
            _ => None,
        };
        self.shadow(&Pat::Tuple(parts.clone()));
        let (Some(at), [before, after]) = (at, &parts.elems.iter().collect::<Vec<_>>()[..]) else {
            return self.refuse(value.span(), "cannot read this line");
        };
        for (name, is_before) in [(before, true), (after, false)] {
            match name {
                Pat::Ident(name) if name.mutability.is_none() => {
                    let part = Name::Part { at, is_before };
                    self.names.insert(name.ident.to_string(), part);
                }
                Pat::Wild(_) => {}
                _ => return self.refuse(value.span(), "cannot read this line"),
            }
        }
        let whole = self.around(at, true, Rule::any(), value.span())?;
        self.add(&whole);
        Ok(())
    }

    fn separator(&self, expr: &Expr) -> Option<char> {
        if let Expr::Lit(value) = strip(expr)
            && let Lit::Char(c) = &value.lit
        {
            return Some(c.value());
        }
        let text = self.literal_text(expr)?;
        let mut chars = text.chars();
        chars.next().filter(|_| chars.next().is_none())
    }

    /// What a rule for one part means for the whole text.
    fn around(
        &self,
        at: char,
        is_before: bool,
        rule: Rule,
        span: Span,
    ) -> Result<Values, Unreadable> {
        let (before, after) = if is_before {
            (rule, Rule::any())
        } else {
            (Rule::any(), rule)
        };
        match Rule::split(at, before, after) {
            Some(rule) => Ok(Values::Text(rule)),
            None => self.refuse(span, "cannot read a list of words for a part of the text"),
        }
    }

    fn part_reading(
        &mut self,
        (at, is_before): (char, bool),
        reading: Reading,
        span: Span,
    ) -> Result<Values, Unreadable> {
        if let Some(err) = reading.unread {
            self.skip(err);
        }
        match reading.values {
            Values::Text(rule) => self.around(at, is_before, rule, span),
            _ => self.refuse(span, "cannot read this condition"),
        }
    }

    /// The one part of the text that the expression is about.
    fn part_in(&self, expr: &Expr) -> Option<(String, (char, bool))> {
        let words = flat(expr.to_token_stream());
        let mut found = self.names.iter().filter(|(name, _)| words.contains(name));
        match (found.next(), found.next()) {
            (Some((name, Name::Part { at, is_before })), None) => {
                Some((name.clone(), (*at, *is_before)))
            }
            _ => None,
        }
    }

    fn take_first(&mut self, name: Option<&Pat>, value: &Expr) -> Result<(), Unreadable> {
        if let (Some(Pat::Ident(name)), Expr::MethodCall(call)) = (name, value)
            && call.method == "next"
            && let Some(chars) = ident(&call.receiver)
            && let Some(Name::Chars { rest: false }) = self.names.get(&chars)
        {
            self.names.insert(chars, Name::Chars { rest: true });
            self.names.insert(name.ident.to_string(), Name::First);
            self.add(&Values::Text(Rule::length(1, None)));
            return Ok(());
        }
        self.refuse(value.span(), "cannot read this line")
    }

    fn name(&self, expr: &Expr) -> Option<Name> {
        self.names.get(&ident(expr)?).copied()
    }

    fn is_value(&self, expr: &Expr) -> bool {
        match strip(expr) {
            Expr::MethodCall(call) if call.args.is_empty() => {
                matches!(
                    call.method.to_string().as_str(),
                    "as_str" | "as_ref" | "borrow"
                ) && self.is_value(&call.receiver)
            }
            _ => self.name(expr) == Some(Name::Value),
        }
    }

    fn is_text(&self, expr: &Expr) -> bool {
        matches!(self.values, Values::Text(_)) && self.is_value(expr)
    }

    /// Whether the expression is a method without arguments on the text itself.
    fn is_text_method(&self, expr: &Expr, method: &str) -> bool {
        matches!(expr, Expr::MethodCall(call)
            if call.method == method && call.args.is_empty() && self.is_text(&call.receiver))
    }

    fn is_length(&self, expr: &Expr) -> bool {
        self.name(expr) == Some(Name::Length)
            || matches!(expr, Expr::MethodCall(call)
                if call.method == "count" && self.is_text_method(&call.receiver, "chars"))
    }

    /// `len()`, which counts the bytes of a text.
    fn is_byte_length(&self, expr: &Expr) -> bool {
        self.name(expr) == Some(Name::ByteLength)
            || matches!(expr, Expr::MethodCall(call)
                if call.method == "len" && call.args.is_empty() && self.is_value(&call.receiver))
    }

    fn check(&mut self, condition: &Expr, answer: bool) {
        let more = self.condition(condition, answer);
        self.add(&more);
    }

    /// The values where the condition has this answer, or more if a part cannot be read.
    fn condition(&mut self, expr: &Expr, answer: bool) -> Values {
        self.read_condition(expr, answer).unwrap_or_else(|err| {
            self.forget(expr);
            self.skip(err);
            self.values.all()
        })
    }

    fn read_condition(&mut self, expr: &Expr, answer: bool) -> Result<Values, Unreadable> {
        match expr {
            Expr::Paren(inner) => return Ok(self.condition(&inner.expr, answer)),
            Expr::Unary(unary) if matches!(unary.op, UnOp::Not(_)) => {
                return Ok(self.condition(&unary.expr, !answer));
            }
            Expr::Binary(binary) => {
                let is_or = matches!(binary.op, BinOp::Or(_));
                if is_or || matches!(binary.op, BinOp::And(_)) {
                    if is_or == answer {
                        let was = std::mem::replace(&mut self.in_either, true);
                        let left = self.condition(&binary.left, answer);
                        let right = self.condition(&binary.right, answer);
                        self.in_either = was;
                        return Ok(left.or(&right));
                    }
                    let left = self.condition(&binary.left, answer);
                    return Ok(left.and(&self.condition(&binary.right, answer)));
                }
            }
            _ => {}
        }
        // is_word(&s)
        if let Expr::Call(call) = expr
            && let (Expr::Path(function), Some(value), 1) =
                (&*call.func, call.args.first(), call.args.len())
            && self.is_value(value)
        {
            let reading = self.answered(&function.path, answer)?;
            if let Some(err) = reading.unread {
                self.skip(err);
            }
            return Ok(reading.values);
        }
        if let Some((name, part)) = self.part_in(expr) {
            let text = Values::Text(Rule::any());
            let mut reader = Reader::new(self.source, self.ty, self.path, text);
            reader.names.insert(name, Name::Value);
            reader.in_either = self.in_either;
            reader.open.clone_from(&self.open);
            let more = reader.read_condition(expr, answer)?;
            reader.add(&more);
            let reading = reader.finish()?;
            return self.part_reading(part, reading, expr.span());
        }
        if let Some(found) = self.measure(expr, answer) {
            return found;
        }
        match self.values {
            Values::Text(_) => self.text_condition(expr, answer).map(Values::Text),
            Values::Bytes(_) => self.first_byte(expr, answer).map(Values::Bytes),
            Values::Number(_) => self.refuse(expr.span(), "cannot read this condition"),
        }
    }

    /// `bytes.first() == Some(&2)`
    fn first_byte(&self, expr: &Expr, answer: bool) -> Result<Bytes, Unreadable> {
        let is_first = |expr: &Expr| {
            matches!(expr, Expr::MethodCall(call)
                if call.method == "first" && call.args.is_empty() && self.is_value(&call.receiver))
        };
        if let Expr::Binary(binary) = expr
            && let BinOp::Eq(_) | BinOp::Ne(_) = binary.op
            && is_first(&binary.left)
            && let Expr::Call(some) = &*binary.right
            && some.func.to_token_stream().to_string() == "Some"
            && let Some(Expr::Reference(byte)) = some.args.first()
        {
            let byte = u8::try_from(self.amount(&byte.expr)?)
                .or_else(|_large| self.refuse(expr.span(), "expected one byte"))?;
            let is_equal = matches!(binary.op, BinOp::Eq(_));
            return Ok(Bytes::starts_with(byte, is_equal == answer));
        }
        self.refuse(expr.span(), "cannot read this condition")
    }

    /// A comparison of a number, or of the length of a text or of bytes.
    fn measure(&mut self, expr: &Expr, answer: bool) -> Option<Result<Values, Unreadable>> {
        let matched = match expr {
            Expr::Macro(call) if call.mac.path.is_ident("matches") => matches_arguments(&call.mac),
            _ => None,
        };
        let (subject, amounts) = match expr {
            // matches!(len, 1..=20)
            Expr::Macro(_) => {
                let (subject, pattern) = matched.as_ref()?;
                if !self.is_measured(subject) {
                    return None;
                }
                (subject, self.amounts(pattern))
            }
            Expr::Binary(binary) => {
                let left = self.is_measured(&binary.left);
                if !left && !self.is_measured(&binary.right) {
                    return None;
                }
                let (subject, limit) = if left {
                    (&binary.left, &binary.right)
                } else {
                    (&binary.right, &binary.left)
                };
                let amounts = self.amount(limit).and_then(|limit| {
                    let found = match (&binary.op, left) {
                        (BinOp::Gt(_), true) | (BinOp::Lt(_), false) => Amounts::to(limit).not(),
                        (BinOp::Lt(_), true) | (BinOp::Gt(_), false) => Amounts::from(limit).not(),
                        (BinOp::Ge(_), true) | (BinOp::Le(_), false) => Amounts::from(limit),
                        (BinOp::Le(_), true) | (BinOp::Ge(_), false) => Amounts::to(limit),
                        (BinOp::Eq(_), _) => Amounts::one(limit),
                        (BinOp::Ne(_), _) => Amounts::except(limit),
                        _ => return self.refuse(expr.span(), "cannot read this comparison"),
                    };
                    Ok(found)
                });
                (&**subject, amounts)
            }
            // (MIN..=MAX).contains(&len)
            Expr::MethodCall(call) if call.method == "contains" => {
                let (Expr::Range(range), Some(subject)) =
                    (strip(&call.receiver), call.args.first())
                else {
                    return None;
                };
                let subject = strip(subject);
                if !self.is_measured(subject) {
                    return None;
                }
                (subject, self.range(range))
            }
            _ => return None,
        };
        let amounts = match amounts {
            Ok(amounts) if answer => amounts,
            Ok(amounts) => amounts.not(),
            Err(err) => return Some(Err(err)),
        };
        Some(match &self.values {
            Values::Number(_) => Ok(Values::Number(amounts)),
            Values::Bytes(_) => Ok(Values::Bytes(Bytes::length(&amounts))),
            Values::Text(_) => {
                let rule = Rule::lengths(&amounts);
                if !self.is_byte_length(strip(subject)) {
                    return Some(Ok(Values::Text(rule)));
                }
                if self.in_either {
                    return Some(
                        self.refuse(expr.span(), "this counts bytes, SQL counts characters"),
                    );
                }
                self.byte_lengths.push((rule, subject.span()));
                Ok(self.values.all())
            }
        })
    }

    fn range(&self, range: &syn::ExprRange) -> Result<Amounts, Unreadable> {
        let from = match &range.start {
            Some(start) => Amounts::from(self.amount(start)?),
            None => Amounts::from(i128::MIN),
        };
        let to = match (&range.end, &range.limits) {
            (Some(end), RangeLimits::Closed(_)) => Amounts::to(self.amount(end)?),
            (Some(end), RangeLimits::HalfOpen(_)) => {
                Amounts::to(self.amount(end)?.saturating_sub(1))
            }
            (None, _) => Amounts::from(i128::MIN),
        };
        Ok(from.and(&to))
    }

    fn amounts(&self, pattern: &Pat) -> Result<Amounts, Unreadable> {
        match pattern {
            Pat::Or(cases) => {
                let mut all = cases.cases.iter().map(|case| self.amounts(case));
                let first = all.next().unwrap_or_else(|| Ok(Amounts::from(0).not()))?;
                all.try_fold(first, |all, case| Ok(all.or(&case?)))
            }
            Pat::Paren(inner) => self.amounts(&inner.pat),
            Pat::Lit(value) => Ok(Amounts::one(self.amount(&Expr::Lit(value.clone()))?)),
            Pat::Range(range) => self.range(range),
            _ => self.refuse(pattern.span(), "cannot read this pattern"),
        }
    }

    fn is_measured(&self, expr: &Expr) -> bool {
        let expr = strip(expr);
        match self.values {
            Values::Number(_) => self.is_value(expr),
            Values::Bytes(_) => self.is_byte_length(expr),
            Values::Text(_) => self.is_byte_length(expr) || self.is_length(expr),
        }
    }

    fn text_condition(&mut self, expr: &Expr, answer: bool) -> Result<Rule, Unreadable> {
        let words = |words: Vec<String>, answer: bool| {
            if answer {
                Rule::listed(words)
            } else {
                Rule::except(words)
            }
        };
        match expr {
            Expr::Binary(binary) if self.is_text(&binary.left) => {
                let answer = match binary.op {
                    BinOp::Eq(_) => answer,
                    BinOp::Ne(_) => !answer,
                    _ => return self.refuse(expr.span(), "cannot read this condition"),
                };
                // s != s.trim()
                if let (Some(rule), true) = (clean(&binary.right, &|e| self.is_value(e)), answer) {
                    return Ok(rule);
                }
                match self.literal_text(&binary.right) {
                    Some(text) => Ok(words(vec![text], answer)),
                    None => self.refuse(expr.span(), "cannot read this condition"),
                }
            }
            Expr::MethodCall(call) => self.method_condition(call, answer),
            Expr::Macro(call) if call.mac.path.is_ident("matches") => {
                let Some((value, pattern)) = matches_arguments(&call.mac) else {
                    return self.refuse(expr.span(), "cannot read this condition");
                };
                if !self.is_text(&value) {
                    return self.first_condition(expr, answer);
                }
                match texts_of(&pattern) {
                    Some(found) => Ok(words(found, answer)),
                    None => self.refuse(expr.span(), "cannot read this condition"),
                }
            }
            _ => self.first_condition(expr, answer),
        }
    }

    fn method_condition(
        &mut self,
        call: &ExprMethodCall,
        answer: bool,
    ) -> Result<Rule, Unreadable> {
        let receiver = strip(&call.receiver);
        let method = call.method.to_string();
        let blank = || Set::of(char::is_whitespace);
        match (method.as_str(), call.args.first()) {
            ("is_empty", None) if self.is_text(receiver) => Ok(if answer {
                Rule::length(0, Some(0))
            } else {
                Rule::length(1, None)
            }),
            ("is_empty", None) if self.is_text_method(receiver, "trim") => Ok(if answer {
                Rule::every(blank())
            } else {
                Rule::beyond(blank())
            }),
            ("starts_with" | "ends_with" | "contains", Some(part)) if self.is_text(receiver) => {
                self.part_condition(&method, part, answer)
            }
            ("contains", Some(value)) if self.is_text(strip(value)) => {
                let words = self.words(receiver)?;
                Ok(if answer {
                    Rule::listed(words)
                } else {
                    Rule::except(words)
                })
            }
            ("is_match", Some(value)) if self.is_text(strip(value)) => self.regex(receiver, answer),
            ("all" | "any", Some(test)) => {
                let bytes = self.is_text_method(receiver, "bytes");
                let name = self.name(receiver);
                let rest = match name {
                    Some(Name::Chars { rest }) => rest,
                    _ if bytes || self.is_text_method(receiver, "chars") => false,
                    Some(Name::NoChars) => {
                        let what = "a test before this one has used the characters up";
                        return self.refuse(receiver.span(), what);
                    }
                    _ => return self.refuse(receiver.span(), "cannot read this list"),
                };
                let set = self.test(test)?;
                if bytes && !set.is_ascii() {
                    return self.refuse(call.span(), "this checks bytes, SQL checks characters");
                }
                // The test uses the characters up. A second one would see none of them.
                if let (Some(_), Some(name)) = (name, ident(receiver)) {
                    self.names.insert(name, Name::NoChars);
                }
                let set = if method == "all" { set } else { set.not() };
                match ((method == "all") == answer, rest) {
                    (true, true) => Ok(Rule::rest(set)),
                    (true, false) => Ok(Rule::every(set)),
                    (false, false) => Ok(Rule::beyond(set)),
                    (false, true) => self.refuse(call.span(), "cannot read this condition"),
                }
            }
            _ => self.first_condition(&Expr::MethodCall(call.clone()), answer),
        }
    }

    /// `starts_with`, `ends_with` or `contains` with a text, a character or a test for one.
    fn part_condition(&self, method: &str, part: &Expr, answer: bool) -> Result<Rule, Unreadable> {
        if let Some(text) = self.literal_text(part) {
            let look = |wanted: bool, look: Look| wanted.then(|| Hir::look(look));
            let parts = look(method == "starts_with", Look::Start)
                .into_iter()
                .chain([Hir::literal(text.into_bytes())])
                .chain(look(method == "ends_with", Look::End));
            return match Pattern::new(&Hir::concat(parts.collect())) {
                Some(pattern) => Ok(Rule::pattern(pattern, answer)),
                None => self.refuse(part.span(), "this text is too long"),
            };
        }
        let set = match strip(part) {
            Expr::Array(chars) => chars.elems.iter().try_fold(Set::none(), |set, c| {
                let one = self.literal(c)?;
                Ok(set.or(&Set::new([(one, one)])))
            })?,
            Expr::Lit(_) => {
                let one = self.literal(strip(part))?;
                Set::new([(one, one)])
            }
            test => self.test(test)?,
        };
        Ok(match (method, answer) {
            ("starts_with", true) => Rule::first(set).and(&Rule::length(1, None)),
            ("starts_with", false) => Rule::first(set.not()),
            ("ends_with", true) => Rule::last(set).and(&Rule::length(1, None)),
            ("ends_with", false) => Rule::last(set.not()),
            (_, true) => Rule::beyond(set.not()),
            (_, false) => Rule::every(set.not()),
        })
    }

    /// A test of the first character, such as `first.is_ascii_lowercase()`.
    fn first_condition(&self, expr: &Expr, answer: bool) -> Result<Rule, Unreadable> {
        let mut names = self.names.iter();
        let Some((name, _)) = names.find(|(_, name)| **name == Name::First) else {
            return self.refuse(expr.span(), "cannot read this condition");
        };
        let set = self.characters(expr, name)?;
        Ok(Rule::first(if answer { set } else { set.not() }))
    }

    /// One check of `#[validate(...)]`.
    fn validator(&self, rule: &Meta) -> Result<Test, Unreadable> {
        let unknown = || Unreadable {
            what: "cannot read this check".to_owned(),
            place: place(self.path, rule.span()),
        };
        let name = rule.path().to_token_stream().to_string();
        let is_text = matches!(self.values, Values::Text(_));
        let mut test = Test::Always;
        for option in options(rule) {
            let own = option.path().to_token_stream().to_string();
            if own == "message" || own == "code" {
                continue;
            }
            let Meta::NameValue(pair) = &option else {
                return Err(unknown());
            };
            // Old versions take the name of a constant as a text.
            let value = match literal(&option) {
                Some(text) if ["length", "range"].contains(&name.as_str()) => {
                    syn::parse_str(&text).map_err(|_| unknown())?
                }
                _ => pair.value.clone(),
            };
            let limit = |op: &str| {
                let amounts = checks::compared_with(op, self.amount(&value)?);
                amounts.ok_or_else(unknown)
            };
            let one = match (name.as_str(), own.as_str(), is_text) {
                ("length", "min", true) => Test::length(&limit(">=")?),
                ("length", "max", true) => Test::length(&limit("<=")?),
                ("length", "equal", true) => Test::length(&limit("==")?),
                ("range", "min", false) => Test::number(&limit(">=")?),
                ("range", "max", false) => Test::number(&limit("<=")?),
                ("range", "exclusive_min", false) => Test::number(&limit(">")?),
                ("range", "exclusive_max", false) => Test::number(&limit("<")?),
                ("regex", "path", true) => {
                    Test::texts(self.regex(&value, true)?, self.regex(&value, false)?)
                }
                ("contains", "pattern", true) => {
                    let text = self.literal_text(&value);
                    let test = text.and_then(|text| Test::part(&text, false, false));
                    test.ok_or_else(unknown)?
                }
                _ => return Err(unknown()),
            };
            test = test.and(one);
        }
        match (&test, name.as_str()) {
            (Test::Always, "required" | "nested") => Ok(test),
            (Test::Always, _) => Err(unknown()),
            _ => Ok(test),
        }
    }

    /// A pattern as a text, or a constant or `static` with a `Regex`.
    fn regex(&self, expr: &Expr, answer: bool) -> Result<Rule, Unreadable> {
        let text = self.literal_text(expr).or_else(|| match strip(expr) {
            Expr::Path(path) => regex_text(self.constant(&path.path)?.to_token_stream()),
            _ => None,
        });
        let Some(text) = text else {
            return self.refuse(expr.span(), "cannot find this pattern");
        };
        let Ok(hir) = regex_syntax::parse(&text) else {
            return self.refuse(expr.span(), "cannot read this pattern");
        };
        match Pattern::new(&hir) {
            Some(pattern) => Ok(Rule::pattern(pattern, answer)),
            None => self.refuse(
                expr.span(),
                "this pattern is too long, or has `^` or `$` in its middle",
            ),
        }
    }

    /// A text in the code, or in a constant.
    fn literal_text(&self, expr: &Expr) -> Option<String> {
        match strip(expr) {
            Expr::Lit(value) => match &value.lit {
                Lit::Str(text) => Some(text.value()),
                _ => None,
            },
            Expr::Path(path) => self.literal_text(self.constant(&path.path)?),
            _ => None,
        }
    }

    fn constant(&self, path: &SynPath) -> Option<&'a Expr> {
        let key = function_key(self.ty, path);
        let find = |key: &(String, String)| {
            let found = self.source.constants.get(key)?;
            let (_, value) = one(found, self.path, |(path, value)| (path, value))?;
            Some(value)
        };
        find(&key).or_else(|| find(&(String::new(), key.1.clone())))
    }

    fn number(&self, expr: &Expr) -> Result<usize, Unreadable> {
        let amount = self.amount(expr)?;
        usize::try_from(amount).or_else(|_negative| self.refuse(expr.span(), "expected a length"))
    }

    fn amount(&self, expr: &Expr) -> Result<i128, Unreadable> {
        let found = match expr {
            Expr::Unary(minus) if matches!(minus.op, UnOp::Neg(_)) => {
                return self.amount(&minus.expr).map(|amount| -amount);
            }
            Expr::Lit(value) => match &value.lit {
                Lit::Int(number) => number.base10_parse().ok(),
                _ => None,
            },
            Expr::Paren(inner) => return self.amount(&inner.expr),
            Expr::Cast(inner) => return self.amount(&inner.expr),
            Expr::Binary(sum) => {
                let (left, right) = (self.amount(&sum.left)?, self.amount(&sum.right)?);
                match sum.op {
                    BinOp::Add(_) => left.checked_add(right),
                    BinOp::Sub(_) => left.checked_sub(right),
                    BinOp::Mul(_) => left.checked_mul(right),
                    BinOp::Shl(_) => u32::try_from(right)
                        .ok()
                        .filter(|by| *by < 64)
                        .and_then(|by| left.checked_mul(1 << by)),
                    _ => None,
                }
            }
            Expr::Path(path) => match self.constant(&path.path) {
                Some(value) => return self.amount(value),
                // u32::MAX
                None => {
                    let (ty, name) = function_key(self.ty, &path.path);
                    integer(&ty).and_then(|all| match name.as_str() {
                        "MAX" => all.last(),
                        "MIN" => all.first(),
                        _ => None,
                    })
                }
            },
            _ => None,
        };
        found.map_or_else(|| self.refuse(expr.span(), "cannot find this number"), Ok)
    }

    fn words(&self, expr: &Expr) -> Result<Vec<String>, Unreadable> {
        match strip(expr) {
            Expr::Path(path) => match self.constant(&path.path) {
                Some(value) => self.words(value),
                None => self.refuse(expr.span(), "cannot find this list"),
            },
            Expr::Array(array) => array
                .elems
                .iter()
                .map(|word| match word {
                    Expr::Lit(value) => match &value.lit {
                        Lit::Str(text) => Ok(text.value()),
                        _ => self.refuse(word.span(), "expected a text"),
                    },
                    _ => self.refuse(word.span(), "expected a text"),
                })
                .collect(),
            _ => self.refuse(expr.span(), "cannot find this list"),
        }
    }

    /// The characters that pass a closure or a function such as `char::is_control`.
    fn test(&self, test: &Expr) -> Result<Set, Unreadable> {
        match test {
            Expr::Closure(closure) => {
                let argument = closure.inputs.first().map(|pattern| match pattern {
                    Pat::Reference(inner) => &*inner.pat,
                    Pat::Type(typed) => &*typed.pat,
                    other => other,
                });
                match argument {
                    Some(Pat::Ident(name)) => {
                        self.characters(&closure.body, &name.ident.to_string())
                    }
                    _ => self.refuse(closure.span(), "cannot read this test"),
                }
            }
            Expr::Path(function) => match known_set(&last_segment(&function.path)) {
                Some(set) => Ok(set),
                None => self.refuse(test.span(), "cannot read this test"),
            },
            _ => self.refuse(test.span(), "cannot read this test"),
        }
    }

    fn characters(&self, expr: &Expr, name: &str) -> Result<Set, Unreadable> {
        let is_name = |expr: &Expr| {
            let value = match strip(expr) {
                // Only this cast keeps every byte and character.
                Expr::Cast(cast) if cast.ty.to_token_stream().to_string() == "char" => &cast.expr,
                other => other,
            };
            ident(strip(value)).is_some_and(|found| found == name)
        };
        match expr {
            Expr::Paren(inner) => self.characters(&inner.expr, name),
            Expr::Block(block) => match &block.block.stmts[..] {
                [Stmt::Expr(only, None)] => self.characters(only, name),
                _ => self.refuse(expr.span(), "cannot read this test"),
            },
            Expr::Unary(unary) if matches!(unary.op, UnOp::Not(_)) => {
                Ok(self.characters(&unary.expr, name)?.not())
            }
            Expr::Binary(binary) => match binary.op {
                BinOp::Or(_) => Ok(self
                    .characters(&binary.left, name)?
                    .or(&self.characters(&binary.right, name)?)),
                BinOp::And(_) => Ok(self
                    .characters(&binary.left, name)?
                    .and(&self.characters(&binary.right, name)?)),
                BinOp::Eq(_) | BinOp::Ne(_) if is_name(&binary.left) => {
                    let set = self.literal(&binary.right)?;
                    let one = Set::new([(set, set)]);
                    Ok(if matches!(binary.op, BinOp::Eq(_)) {
                        one
                    } else {
                        one.not()
                    })
                }
                _ => self.refuse(expr.span(), "cannot read this test"),
            },
            // ('a'..='z').contains(&c)
            Expr::MethodCall(call)
                if call.method == "contains" && call.args.first().is_some_and(is_name) =>
            {
                match strip(&call.receiver) {
                    Expr::Range(range) => match (&range.start, &range.end, &range.limits) {
                        (Some(from), Some(to), RangeLimits::Closed(_)) => {
                            Ok(Set::new([(self.literal(from)?, self.literal(to)?)]))
                        }
                        _ => self.refuse(expr.span(), "cannot read this range"),
                    },
                    _ => self.refuse(expr.span(), "cannot read this test"),
                }
            }
            Expr::MethodCall(call) if call.args.is_empty() && is_name(&call.receiver) => {
                match known_set(&call.method.to_string()) {
                    Some(set) => Ok(set),
                    None => self.refuse(call.span(), "cannot read this test"),
                }
            }
            Expr::Macro(call) if call.mac.path.is_ident("matches") => {
                match matches_arguments(&call.mac) {
                    Some((value, pattern)) if is_name(&value) => self.pattern(&pattern),
                    _ => self.refuse(expr.span(), "cannot read this test"),
                }
            }
            _ => self.refuse(expr.span(), "cannot read this test"),
        }
    }

    fn pattern(&self, pattern: &Pat) -> Result<Set, Unreadable> {
        match pattern {
            Pat::Or(cases) => cases
                .cases
                .iter()
                .try_fold(Set::none(), |set, case| Ok(set.or(&self.pattern(case)?))),
            Pat::Paren(inner) => self.pattern(&inner.pat),
            Pat::Lit(value) => {
                let one = self.literal(&Expr::Lit(value.clone()))?;
                Ok(Set::new([(one, one)]))
            }
            Pat::Range(range) if matches!(range.limits, RangeLimits::Closed(_)) => {
                match (&range.start, &range.end) {
                    (Some(from), Some(to)) => {
                        Ok(Set::new([(self.literal(from)?, self.literal(to)?)]))
                    }
                    _ => self.refuse(pattern.span(), "cannot read this range"),
                }
            }
            _ => self.refuse(pattern.span(), "cannot read this pattern"),
        }
    }

    fn literal(&self, expr: &Expr) -> Result<u32, Unreadable> {
        match expr {
            Expr::Lit(value) => match &value.lit {
                Lit::Char(c) => Ok(u32::from(c.value())),
                Lit::Byte(b) => Ok(u32::from(b.value())),
                _ => self.refuse(expr.span(), "expected a character"),
            },
            _ => self.refuse(expr.span(), "expected a character"),
        }
    }
}

/// The standard tests, with the answers of the standard library itself.
fn known_set(name: &str) -> Option<Set> {
    let test: fn(char) -> bool = match name {
        "is_ascii_alphabetic" => |c| c.is_ascii_alphabetic(),
        "is_ascii_alphanumeric" => |c| c.is_ascii_alphanumeric(),
        "is_ascii_digit" => |c| c.is_ascii_digit(),
        "is_ascii_hexdigit" => |c| c.is_ascii_hexdigit(),
        "is_ascii_lowercase" => |c| c.is_ascii_lowercase(),
        "is_ascii_uppercase" => |c| c.is_ascii_uppercase(),
        "is_alphabetic" => char::is_alphabetic,
        "is_alphanumeric" => char::is_alphanumeric,
        "is_control" => char::is_control,
        "is_lowercase" => char::is_lowercase,
        "is_numeric" => char::is_numeric,
        "is_uppercase" => char::is_uppercase,
        "is_whitespace" => char::is_whitespace,
        _ => return None,
    };
    Some(Set::of(test))
}

fn strip(expr: &Expr) -> &Expr {
    match expr {
        Expr::Paren(inner) => strip(&inner.expr),
        Expr::Reference(inner) => strip(&inner.expr),
        Expr::Unary(unary) if matches!(unary.op, UnOp::Deref(_)) => strip(&unary.expr),
        other => other,
    }
}

fn ident(expr: &Expr) -> Option<String> {
    match strip(expr) {
        Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
        _ => None,
    }
}

/// Methods that copy a value as it is.
const COPIES: &[&str] = &["to_owned", "to_string", "into", "clone", "into_owned"];

/// What a method leaves unchanged that cleans a text up.
fn clean_method(name: &str) -> Option<Rule> {
    match name {
        "trim" => Some(Rule::trimmed(&Set::of(char::is_whitespace))),
        "lowercase" | "to_lowercase" => Some(Rule::every(Set::of(|c| c.to_lowercase().eq([c])))),
        "uppercase" | "to_uppercase" => Some(Rule::every(Set::of(|c| c.to_uppercase().eq([c])))),
        "to_ascii_lowercase" => Some(Rule::every(Set::of(|c| !c.is_ascii_uppercase()))),
        "to_ascii_uppercase" => Some(Rule::every(Set::of(|c| !c.is_ascii_lowercase()))),
        _ => None,
    }
}

/// The texts that a chain such as `s.trim().to_ascii_lowercase()` leaves unchanged. Nothing if the
/// expression is not such a chain on the text.
fn clean(expr: &Expr, is_text: &dyn Fn(&Expr) -> bool) -> Option<Rule> {
    let Expr::MethodCall(call) = strip(expr) else {
        return None;
    };
    let name = call.method.to_string();
    if !call.args.is_empty() {
        return None;
    }
    let before = clean(&call.receiver, is_text);
    let is_start = is_text(&call.receiver);
    if COPIES.contains(&name.as_str()) || name == "as_str" {
        return before;
    }
    let own = clean_method(&name)?;
    match before {
        Some(before) => Some(before.and(&own)),
        None => is_start.then_some(own),
    }
}

fn parameter(function: &Function) -> Option<String> {
    match function.signature.inputs.first()? {
        FnArg::Typed(argument) => match &*argument.pat {
            Pat::Ident(name) => Some(name.ident.to_string()),
            _ => None,
        },
        FnArg::Receiver(_) => None,
    }
}

/// The value and the pattern of `matches!(value, pattern)`.
fn matches_arguments(call: &syn::Macro) -> Option<(Expr, Pat)> {
    let parts = |input: syn::parse::ParseStream<'_>| {
        let value: Expr = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Option<Token![,]>>()?;
        Ok((value, pattern))
    };
    parts.parse2(call.tokens.clone()).ok()
}

/// The texts of a pattern such as `"a" | "b"`.
fn texts_of(pattern: &Pat) -> Option<Vec<String>> {
    match pattern {
        Pat::Or(cases) => {
            let texts: Option<Vec<_>> = cases.cases.iter().map(texts_of).collect();
            Some(texts?.concat())
        }
        Pat::Paren(inner) => texts_of(&inner.pat),
        Pat::Lit(value) => match &value.lit {
            Lit::Str(text) => Some(vec![text.value()]),
            _ => None,
        },
        _ => None,
    }
}

/// The text in `Regex::new("...")`.
fn regex_text(tokens: TokenStream) -> Option<String> {
    let mut after_new = false;
    tokens.into_iter().find_map(|token| match token {
        TokenTree::Group(group) => {
            let text = syn::parse2::<syn::LitStr>(group.stream()).ok();
            let found = text.filter(|_| after_new).map(|text| text.value());
            found.or_else(|| regex_text(group.stream()))
        }
        other => {
            after_new = matches!(&other, TokenTree::Ident(name) if name == "new");
            None
        }
    })
}

fn last_expr(block: &Block) -> Option<&Expr> {
    match &block.stmts[..] {
        [Stmt::Expr(value, _)] => Some(value),
        _ => None,
    }
}

/// `{ return Err(...); }`, or `None` for `Err(...)`.
fn ends_with_error(block: &Block) -> bool {
    let is_none = |expr: &Expr| matches!(expr, Expr::Path(path) if path.path.is_ident("None"));
    let value = match last_expr(block) {
        Some(Expr::Return(value)) => value.expr.as_deref(),
        other => other,
    };
    value.is_some_and(|value| is_none(value) || is_err(value))
}

/// `Err(...)`, `None` or a block that ends with it.
fn is_refusal(expr: &Expr) -> bool {
    is_error(expr) || is_err(expr) || matches!(expr, Expr::Path(path) if path.path.is_ident("None"))
}

fn is_error(expr: &Expr) -> bool {
    matches!(expr, Expr::Block(block) if ends_with_error(&block.block))
}

/// The parameters and the body of a macro with one arm and no repetition.
fn macro_definition(tokens: TokenStream) -> Option<(Vec<String>, TokenStream)> {
    let mut groups = tokens.into_iter().filter_map(|token| match token {
        TokenTree::Group(group) => Some(group.stream()),
        _ => None,
    });
    let (Some(pattern), Some(body), None) = (groups.next(), groups.next(), groups.next()) else {
        return None;
    };
    let parameters = split_commas(pattern).into_iter().map(|parameter| {
        let mut tokens = parameter.into_iter();
        match (tokens.next(), tokens.next()) {
            (Some(TokenTree::Punct(dollar)), Some(TokenTree::Ident(name)))
                if dollar.as_char() == '$' =>
            {
                Some(name.to_string())
            }
            _ => None,
        }
    });
    Some((parameters.collect::<Option<_>>()?, body))
}

fn split_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let is_comma = |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ',');
    let tokens: Vec<_> = tokens.into_iter().collect();
    tokens
        .split(is_comma)
        .filter(|part| !part.is_empty())
        .map(|part| part.iter().cloned().collect())
        .collect()
}

fn substitute(
    tokens: TokenStream,
    values: &BTreeMap<String, TokenStream>,
    span: Span,
) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    std::iter::from_fn(move || {
        let token = tokens.next()?;
        Some(match token {
            TokenTree::Punct(dollar) if dollar.as_char() == '$' => {
                let value = match tokens.peek() {
                    Some(TokenTree::Ident(name)) => values.get(&name.to_string()).cloned(),
                    _ => None,
                };
                match value {
                    Some(value) => {
                        tokens.next();
                        value
                    }
                    None => TokenTree::Punct(dollar).into(),
                }
            }
            TokenTree::Group(group) => {
                let inner = substitute(group.stream(), values, span);
                let mut new = Group::new(group.delimiter(), inner);
                new.set_span(span);
                debug_assert_ne!(new.delimiter(), Delimiter::None);
                TokenTree::Group(new).into()
            }
            mut other => {
                other.set_span(span);
                other.into()
            }
        })
    })
    .collect()
}
