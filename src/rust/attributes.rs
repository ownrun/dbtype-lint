//! Read attributes, such as `sqlx(rename = "...")` and `diesel(table_name = ...)`.

use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, ItemStruct, Lit, Meta, Token, Type};

use super::model::Embed;
use super::syntax::{flat, last_segment, without_option};

/// The traits of structs that a query fills, from sqlx, Diesel and SeaORM.
pub(super) const READ: &[&str] = &[
    "FromRow",
    "Queryable",
    "QueryableByName",
    "DeriveEntityModel",
];

/// The traits that need a column with the name of each field. `Queryable` goes by the position.
pub(super) const NAMED: &[&str] = &[
    "Selectable",
    "Insertable",
    "AsChangeset",
    "DeriveEntityModel",
];

/// Such as `diesel(select_expression = ...)` and `sea_orm(ignore)`.
pub(super) fn is_computed(attributes: &[Attribute]) -> bool {
    let named = ["diesel", "sea_orm"].into_iter();
    let mut options = named.flat_map(|name| {
        let all = found(attributes, (name, "")).into_iter();
        all.flat_map(|meta| options(&meta)).collect::<Vec<_>>()
    });
    let names = ["select_expression", "skip_insertion", "ignore"];
    options.any(|one| names.iter().any(|name| one.path().is_ident(name)))
}

/// `sqlx(try_from = "String")` and others turn the value of the column into another one.
pub(super) fn is_converted(attributes: &[Attribute]) -> bool {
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

/// Whether a struct derives one of these traits.
pub(super) fn derives(item: &ItemStruct, names: &[&str]) -> bool {
    let derives = metas(&item.attrs).into_iter();
    let mut derives = derives
        .filter(|meta| meta.path().is_ident("derive"))
        .flat_map(|meta| flat(meta.to_token_stream()));
    derives.any(|one| names.contains(&one.as_str()))
}

/// `#[sqlx(flatten)] audit: Audit` and `#[diesel(embed)]`. Not if another type reads the columns.
pub(super) fn embedded(field: &syn::Field) -> Option<Embed> {
    let has = |library, option| !found(&field.attrs, (library, option)).is_empty();
    let is_embedded = has("sqlx", "flatten") || has("diesel", "embed");
    let others = [
        ("sqlx", "skip"),
        ("sqlx", "try_from"),
        ("diesel", "deserialize_as"),
        ("diesel", "serialize_as"),
    ];
    let is_other = others.iter().any(|(library, option)| has(library, option));
    if !is_embedded || is_other || is_computed(&field.attrs) {
        return None;
    }
    let inner = without_option(&field.ty);
    let Type::Path(path) = inner else {
        return None;
    };
    let last = path.path.segments.last()?;
    let first = path.path.segments.first()?.ident.to_string();
    last.arguments.is_none().then(|| Embed {
        name: last.ident.to_string(),
        package: (path.path.segments.len() > 1).then_some(first),
        prefix: String::new(),
        is_optional: !std::ptr::eq(inner, &field.ty),
    })
}

/// The column of a field, and whether Diesel stores another type. Nothing if it has no column.
pub(super) fn column_name(attributes: &[Attribute], ident: &syn::Ident) -> Option<(String, bool)> {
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
pub(super) fn identifier(option: &Meta) -> Option<String> {
    let name = match option {
        Meta::NameValue(pair) => match &pair.value {
            Expr::Path(path) => last_segment(&path.path),
            _ => literal(option)?,
        },
        _ => return None,
    };
    Some(name.trim_start_matches("r#").to_owned())
}

pub(super) fn nutype(item: &ItemStruct) -> Option<&Attribute> {
    item.attrs
        .iter()
        .find(|attribute| last_segment(attribute.path()) == "nutype")
}

/// The attributes, also those inside of `cfg_attr`.
pub(super) fn metas(attributes: &[Attribute]) -> Vec<Meta> {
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
pub(super) fn options(meta: &Meta) -> Vec<Meta> {
    let Meta::List(list) = meta else {
        return Vec::new();
    };
    let inner = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
    inner.into_iter().flatten().collect()
}

/// The options with this name, such as `("sqlx", "rename_all")`.
pub(super) fn found(attributes: &[Attribute], (attribute, option): (&str, &str)) -> Vec<Meta> {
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
pub(super) fn literal(option: &Meta) -> Option<String> {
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
