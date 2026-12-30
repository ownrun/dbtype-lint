//! Which values a Rust type accepts.

use proc_macro2::Span;
use quote::ToTokens;
use syn::{Attribute, FnArg, ItemStruct, Meta, Type, Visibility};

use super::attributes::nutype;
use super::enums::{enum_rule, is_numbered, texts_of_variants};
use super::model::{Definition, FilePath, Function, Reading, RustType};
use super::reader::Reader;
use super::source::Crate;
use super::syntax::{flat, last_word, place, without_option};
use crate::Values;
use crate::report::Unreadable;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::{self, Step, Test};
use crate::values::rule::Rule;

impl Crate {
    /// Which values the type stores: what `validate` accepts, after the clean-up.
    pub fn values(&self, ty: &RustType) -> Result<Reading, Unreadable> {
        self.read_values(ty, &[])
    }

    /// The values of the type next to these in SQL. They show how the code writes an enum.
    pub fn values_beside(&self, ty: &RustType, sql: &Values) -> Result<Reading, Unreadable> {
        if let Definition::Choices { all, more } = &ty.definition
            && sql.kind() == all.kind()
            && sql.beyond_missing(all).is_none()
            && more.beyond_missing(sql).is_none()
        {
            return Ok(Reading::exact(sql.clone()));
        }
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
            Definition::Constants(values) | Definition::Choices { all: values, .. } => {
                return Ok(Reading::exact(values.clone()));
            }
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
                let key = (ty.name.clone(), "as_str".to_owned());
                let has_as_str = self.functions.contains_key(&key);
                let ignores = self.ignores_sea_orm;
                let (as_str, display) = (as_str.as_ref(), display.as_ref());
                let rule = enum_rule(&ty.path, item, as_str, display, (has_as_str, ignores))?;
                return Ok(Reading::exact(Values::Text(rule)));
            }
        };
        let outer = [outer, &[ty.name.as_str()]].concat();
        let base = self.field(ty, item, &outer)?;
        if let Some(nutype) = nutype(item) {
            return self.nutype_values(ty, nutype, base);
        }
        let read = self.made_values(ty, item, &base, &outer)?;
        // This takes minutes for a large length.
        let is_narrower = || read.values.beyond_missing(&base.values).is_some();
        match skipped_check(item) {
            Some((span, what)) if is_narrower() => Ok(Reading {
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
    pub(super) fn held(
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

/// The limits of a built-in whole number.
pub(super) fn integer(name: &str) -> Option<Amounts> {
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
