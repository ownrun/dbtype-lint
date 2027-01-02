//! The fields of structs that hold the columns of a table.

use std::collections::BTreeSet;
use std::path::Path;

use quote::ToTokens;
use syn::{ItemEnum, ItemStruct, Type};

use super::accepted::integer;
use super::attributes::{
    NAMED, READ, column_name, derives, found, is_computed, is_converted, metas,
};
use super::model::{Column, Definition, Field, Held, Holds, RustType, is_same_or_plural};
use super::source::Crate;
use super::syntax::{flat, place, without_option};
use crate::code::Language;
use crate::plain;
use crate::sql::Schema;
use crate::sql::database::is_same_name;
use crate::stored::{Basic, Native};
use crate::typescript::prisma::{PRISMA, is_prisma};

impl RustType {
    /// The fields that hold the column of its table. Several only if the code is wrong.
    pub(super) fn fields<'a>(&'a self, source: &'a Crate, column: &str) -> Vec<Field<'a>> {
        let item = match &self.definition {
            Definition::Struct(item) => item,
            Definition::Row {
                table: own,
                columns,
                ..
            } => {
                let is_meant = |one: &&Column| match one.is_explicit {
                    true => is_same_name(&one.name, column, str::to_lowercase),
                    false => is_same_name(&one.name, column, plain),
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
        fields.retain(|field| is_same_name(&field.column, column, str::to_lowercase));
        fields
    }

    fn struct_fields<'a>(
        &self,
        source: &'a Crate,
        item: &ItemStruct,
        is_certain: bool,
    ) -> Vec<Field<'a>> {
        // Others can be only written, or filled by hand.
        let (is_read, is_named) = (derives(item, READ), derives(item, NAMED));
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

impl Crate {
    /// The structs for the rows of a table.
    pub fn rows_of(&self, table: &str) -> impl Iterator<Item = &RustType> {
        // Asked for each column of the table, and slow for a large project.
        let mut known = self.rows.borrow_mut();
        let rows = known
            .entry((table.to_owned(), self.types.len()))
            .or_insert_with(|| {
                let all = self.types.iter().enumerate();
                let own = all.filter(|(_, ty)| {
                    let named = || ty.named_table();
                    ty.is_row_of(table)
                        && !named().is_some_and(|own| {
                            self.is_beside(&own, table) || !self.is_exact(&own, table)
                        })
                });
                own.map(|(at, _)| at).collect()
            })
            .clone();
        rows.into_iter().filter_map(|at| self.types.get(at))
    }

    /// Whether this table is only next to the one in the SQL, which has no schema there: with a type
    /// for `users`, one for `archive.users` is for another table.
    pub fn is_beside(&self, own: &str, sql: &str) -> bool {
        let is_main = |name: &str| {
            name.rsplit_once('.')
                .is_none_or(|(schema, _)| schema == "public")
        };
        let mut others = self.types.iter().filter_map(RustType::named_table);
        !sql.contains('.')
            && !is_main(own)
            && others.any(|other| is_main(&other) && plain(&other) == plain(sql))
    }

    /// Whether several models of Django have this table.
    pub fn has_rivals(&self, table: &str) -> bool {
        self.rows_of(table)
            .filter(|ty| ty.is_alone)
            .nth(1)
            .is_some()
    }

    /// Two models of Django have one table only if they are for two databases. Forget those that do
    /// not fit, if another one does. One with fewer columns says nothing: it can be for reading.
    pub fn forget_rivals(&mut self, schema: &Schema) {
        let mut wrong = BTreeSet::new();
        for table in schema.tables.keys().filter(|table| self.has_rivals(table)) {
            let of = |ty: &RustType| -> BTreeSet<String> {
                let fields = ty.row_columns("").into_iter();
                fields.map(|field| field.column.to_lowercase()).collect()
            };
            let rows = self.rows_of(table).filter(|ty| ty.is_alone);
            let rows: Vec<_> = rows.map(|ty| (ty.place.clone(), of(ty))).collect();
            let fits = |all: &BTreeSet<String>| {
                all.iter()
                    .all(|column| schema.items.contains_key(&format!("{table}.{column}")))
            };
            let (good, bad): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(_, all)| fits(all));
            // Django adds `id` by itself, so it is no sign of another table.
            let has_other = |good: &BTreeSet<String>, all: &BTreeSet<String>| {
                good.difference(all).any(|column| column != "id")
            };
            let bad = bad
                .into_iter()
                .filter(|(_, all)| good.iter().any(|(_, good)| has_other(good, all)));
            wrong.extend(bad.map(|(place, _)| place));
        }
        self.types
            .retain(|ty| !ty.is_alone || !wrong.contains(&ty.place));
        self.rows.borrow_mut().clear();
    }

    /// Python code has the exact name of a table, so `userdata` is not `user_data`.
    pub fn is_exact(&self, own: &str, sql: &str) -> bool {
        let last = |name: &str| name.rsplit('.').next().map(str::to_lowercase);
        self.language != Language::Python || last(own) == last(sql)
    }

    /// The fields that hold a column of a table. If Diesel names the table of some, only those.
    pub fn fields(&self, table: &str, column: &str) -> Vec<Field<'_>> {
        let types = self.rows_of(table);
        let mut all: Vec<_> = types.flat_map(|ty| ty.fields(self, column)).collect();
        if all.is_empty() {
            let types = self.rows_of(table);
            all.extend(types.filter_map(|ty| self.embedded(ty, table, column)));
            // Two structs of one table can embed the same one.
            let mut places = BTreeSet::new();
            all.retain(|field| places.insert((field.place.clone(), field.name.clone())));
            // If they do not agree, the name of the column can still lead to a type.
            let differs = |two: &[Field<'_>]| match (two[0].held, two[1].held) {
                (Held::Type(one), Held::Type(other)) => !std::ptr::eq(one, other),
                (one, other) => std::mem::discriminant(&one) != std::mem::discriminant(&other),
            };
            if all.windows(2).any(differs) {
                all.clear();
            }
        }
        let has_certain = all.iter().any(|field| field.is_certain);
        all.into_iter()
            .filter(|field| field.is_certain || !has_certain)
            .collect()
    }

    /// The fields that the code calls columns, with the table that it names.
    pub fn columns(&self) -> Vec<(String, Field<'_>)> {
        let all = self.types.iter().flat_map(|ty| match &ty.definition {
            Definition::Row {
                table: Some(table), ..
            } => {
                let mut fields = ty.row_columns("");
                fields.extend(self.embedded_columns(ty, table));
                fields
                    .into_iter()
                    .map(|field| (table.clone(), field))
                    .collect()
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
        });
        all.collect()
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
            longest: None,
            is_written: false,
            takes_null: match is_option {
                true => Some(true),
                false => is_known.then_some(false),
            },
            basic,
            is_column: true,
        }
    }

    /// The type that a file means with this name. Nothing if several could be meant.
    fn find(&self, name: &str, package: Option<&str>, path: &Path) -> Option<&RustType> {
        // A folder is a package, and most have its name.
        let is_near = |ty: &RustType| match (self.language, package) {
            (Language::Go, Some(package)) => {
                let folder = ty.path.parent().and_then(Path::file_name);
                folder.is_some_and(|folder| folder == package)
            }
            (Language::TypeScript, Some(PRISMA)) => is_prisma(&ty.path),
            (Language::Go, None) => ty.path.parent() == path.parent(),
            (Language::Java | Language::Kotlin | Language::Python, Some(path)) => {
                *ty.path == *Path::new(path)
            }
            _ => *ty.path == *path,
        };
        let all: Vec<_> = self.types.iter().filter(|ty| ty.name == name).collect();
        let near: Vec<_> = all.iter().copied().filter(|ty| is_near(ty)).collect();
        let is_exact = matches!(self.language, Language::Go | Language::Python);
        match (&all[..], &near[..]) {
            (_, [only]) => Some(*only),
            // A type of another package only counts if its folder has the name of the package.
            ([only], _) if package.is_none() || !is_exact => Some(*only),
            _ => None,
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
        let find = |name: &str| self.find(name, package, &owner.path);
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

    /// The type with the name of the table and the column, if there is only one: `OrderStatus` for
    /// `orders.status`. The first words of the table can be missing, as in `ProposalStatus` for
    /// `secret_proposals.status`, unless that is the name of a table of its own.
    pub fn named_after(&self, tables: &[&str], table: &str, column: &str) -> Option<&RustType> {
        let last = table.rsplit('.').next().unwrap_or(table);
        let starts = last
            .match_indices('_')
            .filter_map(|(at, _)| last.get(at + 1..));
        let is_free = |name: &&str| {
            let name = plain(name);
            let mut others = tables.iter().map(|other| plain(other));
            others.all(|one| !is_same_or_plural(&one, &name) && !is_same_or_plural(&name, &one))
        };
        std::iter::once(last)
            .chain(starts.filter(is_free))
            .map(|name| {
                let types = self.types.iter().filter(|ty| !ty.is_row());
                types
                    .filter(|ty| ty.is_named_after_both(name, column))
                    .collect::<Vec<_>>()
            })
            .find(|found| !found.is_empty())
            .and_then(|found| match found[..] {
                [only] if matches!(self.stored(only), Held::Type(_)) => Some(only),
                _ => None,
            })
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
}
