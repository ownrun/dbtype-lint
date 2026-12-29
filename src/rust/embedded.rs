//! Find a column in the structs that another struct embeds or extends. They only add what no struct
//! of the table has itself. If it is unclear whether they belong to the table, they do not count.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::sync::Arc;

use super::attributes::{NAMED, column_name, derives};
use super::model::{Definition, Embed, Field, Held, RustType, is_same_or_plural};
use super::source::Crate;
use crate::code::Language;
use crate::plain;
use crate::stored::Native;

/// The names in the SQL files, to tell for which table a struct is.
#[derive(Debug, Default)]
pub struct Tables {
    /// The columns of the tables, if all are known.
    columns: BTreeMap<String, BTreeSet<String>>,
    /// The tables by the last words of their names: `user_profiles` also by `profiles`.
    ends: BTreeMap<String, BTreeSet<String>>,
}

impl Tables {
    pub fn new<'a>(
        tables: &BTreeMap<String, bool>,
        columns: impl Iterator<Item = &'a String>,
    ) -> Self {
        let mut found = Self::default();
        for (table, has_all) in tables {
            if *has_all {
                found.columns.insert(table.clone(), BTreeSet::new());
            }
            let last = table.rsplit('.').next().unwrap_or(table);
            let after = last.match_indices('_').map(|(at, _)| at + 1);
            for end in std::iter::once(0).chain(after) {
                let end = last.get(end..).unwrap_or_default();
                let all = found.ends.entry(plain(end)).or_default();
                all.insert(plain(table));
            }
        }
        for (table, column) in columns.filter_map(|name| name.rsplit_once('.')) {
            if let Some(all) = found.columns.get_mut(table) {
                all.insert(plain(column));
            }
        }
        found
    }

    /// The tables whose last words are this name, or its plural or singular.
    fn named(&self, name: &str) -> impl Iterator<Item = &String> {
        let mut all = vec![name.to_owned(), format!("{name}s"), format!("{name}es")];
        all.extend(name.strip_suffix('y').map(|start| format!("{start}ies")));
        all.extend(name.strip_suffix('s').map(str::to_owned));
        all.into_iter()
            .filter_map(|name| self.ends.get(&name))
            .flatten()
    }

    /// Whether these names lead to other tables, and not to this one. A whole name says more than
    /// the last words: `Item` is for `items`, and not for `order_items`.
    fn are_for_other(&self, names: impl Iterator<Item = String>, table: &str) -> bool {
        let names: Vec<_> = names.collect();
        let table = &plain(table);
        let is_whole = |name: &String, one: &String| {
            is_same_or_plural(name, one) || is_same_or_plural(one, name)
        };
        if names.iter().any(|name| is_whole(name, table)) {
            return false;
        }
        let pairs = names.iter().flat_map(|name| {
            let tables = self.named(name);
            tables.map(move |one| (name, one))
        });
        let all: Vec<_> = pairs.collect();
        all.iter().any(|(name, one)| is_whole(name, one))
            || !all.is_empty() && all.iter().all(|(_, one)| *one != table)
    }
}

impl RustType {
    /// Whether the code or the name says that this is for the rows of another table, such as
    /// `Profile` or `ProfileSummary` for `user_profiles`.
    fn is_for_other(&self, tables: &Tables, table: &str) -> bool {
        if let Some(own) = self.named_table() {
            return plain(&own) != plain(table);
        }
        let words = self.name.char_indices().skip(1);
        let ends = words.filter(|(_, c)| c.is_uppercase() || *c == '_');
        let ends = ends.map(|(at, _)| at).chain([self.name.len()]);
        let starts = ends.filter_map(|end| Some(plain(self.name.get(..end)?)));
        tables.are_for_other(starts, table)
    }

    /// Whether another table can have the rows of this struct too: `order` next to `orders`.
    fn fits_several(&self, tables: &Tables, table: &str) -> bool {
        let table = plain(table);
        let name = self.table_name();
        let is_whole = |one: &&String| is_same_or_plural(&name, one);
        let mut others = tables.named(&name).filter(is_whole);
        self.named_table().is_none() && others.any(|one| *one != table)
    }
}

/// A struct on the way, the column as it is called there, and whether the struct can be missing.
type Step<'a> = (&'a RustType, String, bool);

impl Crate {
    /// Libraries leave out the fields of Go that begin with a small letter.
    fn is_hidden(&self, field: &str) -> bool {
        let name = field.rsplit('.').next().unwrap_or(field);
        self.language == Language::Go && name.starts_with(|c: char| c == '_' || c.is_lowercase())
    }

    /// Whether the table has all columns of this struct. If not, a query with a `JOIN` can fill it.
    fn is_part_of(&self, ty: &RustType, table: &str, prefix: &str) -> bool {
        let Some(columns) = self.tables.columns.get(table) else {
            return false;
        };
        let has = |name: &str| columns.contains(&plain(&format!("{prefix}{name}")));
        match &ty.definition {
            Definition::Row { columns, .. } => {
                let mut columns = columns.iter().filter(|one| !self.is_hidden(&one.field));
                columns.all(|one| has(&one.name))
            }
            Definition::Struct(item) => {
                let mut columns = item.fields.iter().filter_map(|field| {
                    let ident = field.ident.as_ref()?;
                    Some(column_name(&field.attrs, ident)?.0)
                });
                // Others are read by code of their own, or by the position of the fields.
                let by_name = [&["FromRow", "QueryableByName"], NAMED].concat();
                derives(item, &by_name) && columns.all(|name| has(&name))
            }
            _ => false,
        }
    }

    /// The field of the nearest struct that this one embeds. Nothing if several could be meant.
    pub(super) fn embedded(&self, ty: &RustType, table: &str, column: &str) -> Option<Field<'_>> {
        let first = self.types.iter().find(|one| std::ptr::eq(*one, ty))?;
        if first.embeds().is_empty() || first.fits_several(&self.tables, table) {
            return None;
        }
        let mut level: Vec<Step<'_>> = vec![(first, column.to_owned(), false)];
        let mut nearer = vec![first];
        // A struct can embed itself through a pointer.
        let mut seen = BTreeSet::new();
        while !level.is_empty() {
            let (mut next, mut found, mut is_unclear) = (Vec::new(), Vec::new(), false);
            for (owner, name, is_optional) in &level {
                for one in owner.embeds() {
                    let Some(rest) = name.strip_prefix(&one.prefix.to_lowercase()) else {
                        continue;
                    };
                    let Some(inner) = self.embedded_type(&one, owner) else {
                        // The fields of these two are known, and other packages have no rules.
                        is_unclear |= !["Model", "BaseModel"].contains(&one.name.as_str());
                        continue;
                    };
                    if !seen.insert((inner.place.clone(), rest.to_owned())) {
                        continue;
                    }
                    let mut fields = inner.fields(self, rest);
                    fields.retain(|field| !self.is_hidden(&field.name));
                    let prefix = column.strip_suffix(rest).unwrap_or_default();
                    let is_other = inner.is_for_other(&self.tables, table);
                    // Its own structs hold the columns of the other table too.
                    if is_other || !self.is_part_of(inner, table, prefix) {
                        if !fields.is_empty() {
                            return None;
                        }
                        is_unclear |= !inner.embeds().is_empty();
                        continue;
                    }
                    let is_optional = *is_optional || one.is_optional;
                    found.extend(fields.into_iter().map(|field| (field, is_optional)));
                    next.push((inner, rest.to_owned(), is_optional));
                }
            }
            if found.len() > 1 {
                // The language refuses such a name, or takes one of them by a rule of its own.
                return None;
            }
            if let Some((field, is_optional)) = found.pop() {
                let is_clear = self.is_meant(&field, &nearer, (table, column));
                return is_clear.then(|| Field {
                    // The struct around it is only for this table.
                    names_table: true,
                    native: Native {
                        takes_null: field.native.takes_null.filter(|_| !is_optional),
                        ..field.native
                    },
                    ..field
                });
            }
            if is_unclear {
                return None;
            }
            nearer.extend(next.iter().map(|(ty, ..)| *ty));
            level = next;
        }
        None
    }

    /// Whether nothing says that the field holds something else.
    fn is_meant(
        &self,
        field: &Field<'_>,
        nearer: &[&RustType],
        (table, column): (&str, &str),
    ) -> bool {
        let own = |name: &str| name.rsplit('.').next().map(str::to_owned);
        // `declare status: InvoiceStatus` in the child, with the name of the column in the base.
        let is_same = |ty: &&RustType| match &ty.definition {
            Definition::Row { columns, .. } => {
                let mut columns = columns.iter();
                columns.any(|one| own(&one.field) == own(&field.name))
            }
            _ => false,
        };
        if self.language == Language::TypeScript && nearer.iter().any(is_same) {
            return false;
        }
        match field.held {
            // The name of the type can still lead to a better one.
            Held::Unclear(_) => false,
            // `CustomerStatus` is for `customers.status`, also in a struct without that name.
            Held::Type(ty) => {
                let name = plain(&ty.name);
                let start = name.strip_suffix(&plain(column)).map(str::to_owned);
                let start = start.filter(|start| !start.is_empty());
                !self.tables.are_for_other(start.into_iter(), table)
            }
            Held::Plain | Held::Bool => true,
        }
    }

    /// The struct that is embedded. The file says from where it is, and nothing else counts.
    fn embedded_type(&self, one: &Embed, owner: &RustType) -> Option<&RustType> {
        let from = one.package.as_deref();
        let is_here = |ty: &RustType| match self.language {
            Language::Go => ty.path.parent() == owner.path.parent(),
            _ => ty.path == owner.path,
        };
        let all = self.types.iter().filter(|ty| ty.name == one.name);
        let (here, others): (Vec<_>, Vec<_>) = all.partition(|ty| is_here(ty));
        let is_brought = |name: &str| {
            let key = (Arc::clone(&owner.path), name.to_owned());
            self.brought.contains(&key)
        };
        let meant: Vec<_> = match (self.language, from) {
            (Language::Go, Some(folder)) => {
                let is_meant = |ty: &&RustType| {
                    let own = ty.path.parent().and_then(|own| own.canonicalize().ok());
                    own.is_some_and(|own| own == Path::new(folder))
                };
                others.into_iter().filter(is_meant).collect()
            }
            (Language::TypeScript, Some(from)) => {
                let is_meant = |ty: &&RustType| is_file(&ty.path, &owner.path, from);
                others.into_iter().filter(is_meant).collect()
            }
            (Language::Rust, Some(start)) if !OWN.contains(&start) => return None,
            // It can be in this file or in another one, if both have the name.
            (Language::Rust, Some(_)) => [here, others].concat(),
            (Language::Rust, None) if here.is_empty() => {
                let is_own = is_brought(&one.name) || is_brought("*");
                others.into_iter().filter(|_| is_own).collect()
            }
            _ => here,
        };
        match meant[..] {
            [only] => Some(only),
            _ => None,
        }
    }
}

/// The first part of a path in the same crate.
pub(super) const OWN: &[&str] = &["crate", "self", "super"];

/// Whether an import of TypeScript means this file, or a folder around it with an `index.ts`.
fn is_file(path: &Path, owner: &Path, import: &str) -> bool {
    let import = [".js", ".ts", ".tsx", ".jsx", ".mjs"]
        .iter()
        .find_map(|end| import.strip_suffix(end))
        .unwrap_or(import);
    let path = path.with_extension("");
    if let Some(rest) = import.strip_prefix("@/").or(import.strip_prefix("~/")) {
        return path.ancestors().any(|one| one.ends_with(rest));
    }
    if !import.starts_with('.') {
        return false;
    }
    let mut folder = owner.parent().map(Path::to_owned).unwrap_or_default();
    for part in Path::new(import).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if folder.file_name().is_some() => {
                folder.pop();
            }
            one => folder.push(one),
        }
    }
    path.starts_with(folder)
}
