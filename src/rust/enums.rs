//! The texts and numbers of enums, from their attributes or their own functions.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::Span;
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{Attribute, Expr, ItemEnum, Lit, Meta, Pat, Stmt, Token};

use super::accepted::integer;
use super::attributes::{found, literal, metas, options};
use super::model::{FilePath, Function, Reading, RustType};
use super::reader::Reader;
use super::source::Crate;
use super::syntax::{ident, is_err, is_error, is_test, last_segment, parameter, place};
use crate::Values;
use crate::report::Unreadable;
use crate::values::amount::Amounts;
use crate::values::rule::Rule;

impl Crate {
    /// An enum such as `#[repr(i16)] enum Version { Old = 1, New = 2 }`. The numbers of the
    /// variants and those that `TryFrom` accepts have to agree.
    pub(super) fn numbered(&self, ty: &RustType, item: &ItemEnum) -> Result<Reading, Unreadable> {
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
}

/// Every variant has a number, and `repr` gives their type.
pub(super) fn is_numbered(item: &ItemEnum) -> bool {
    let is_repr = |a: &&Attribute| a.path().is_ident("repr");
    let mut reprs = item
        .attrs
        .iter()
        .filter(is_repr)
        .flat_map(|a| options(&a.meta));
    let is_number = |name: Meta| integer(&name.path().to_token_stream().to_string()).is_some();
    reprs.any(is_number) && item.variants.iter().all(|one| one.discriminant.is_some())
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
pub(super) fn texts_of_variants(function: &Function) -> Option<BTreeMap<String, String>> {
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
        library: "sea_orm",
        style: &[("sea_orm", "rename_all")],
        own: &[("sea_orm", "string_value")],
        // Without a name, it stores a number.
        default_style: "",
        derive: Some("DeriveActiveEnum"),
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
            // In SeaORM, `rename = "UPPERCASE"` is the style of one variant.
            let restyled = match self.library {
                "sea_orm" => text(&variant.attrs, &[("sea_orm", "rename")])?,
                _ => None,
            };
            let style = restyled.as_deref().unwrap_or(style);
            let name = variant.ident.to_string();
            // SeaORM makes `Admin` of `admin` in this style, and `serde` does not.
            let is_odd = self.library == "sea_orm"
                && style == "PascalCase"
                && !name.starts_with(|c: char| c.is_ascii_uppercase());
            own.or_else(|| styled(&name, style).filter(|_| !is_odd))
                .ok_or_else(|| {
                    let what = "cannot tell the text of this variant, name it with rename";
                    (variant.span(), what.to_owned())
                })
        });
        words.collect()
    }
}

/// `derive(Type)` can be the one of `sqlx`.
fn derives_type(item: &ItemEnum) -> bool {
    let attributes = metas(&item.attrs);
    let mut derives = attributes
        .iter()
        .filter(|meta| meta.path().is_ident("derive"));
    derives.any(|meta| options(meta).iter().any(|one| one.path().is_ident("Type")))
}

fn used_variants(item: &ItemEnum) -> impl Iterator<Item = &syn::Variant> {
    let variants = item.variants.iter();
    variants.filter(|variant| !is_test(&variant.attrs))
}

/// The texts of an enum. `sqlx` and Diesel write to the database, so they decide, and SeaORM if
/// neither they nor `as_str` say something else. Without them, `as_str`, `strum` and `serde` must agree, and `serde` alone only shows what JSON gets. `Display`
/// can be for people, so it only counts next to a `serde` that agrees.
pub(super) fn enum_rule(
    path: &FilePath,
    item: &ItemEnum,
    texts: Option<&BTreeMap<String, String>>,
    display: Option<&BTreeMap<String, String>>,
    (has_as_str, ignores_sea_orm): (bool, bool),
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
            .filter_map(|naming| match naming.words(item) {
                // It stores numbers, or a name is not clear. Then the others count.
                Err(_) if naming.library == "sea_orm" => None,
                words => Some(words.map(|words| (naming.library, words)).map_err(refuse)),
            })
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
    // The code can also write to another database, without SeaORM. So what it says itself counts.
    let own = texts.and_then(|texts| written("as_str", texts).ok());
    let is_alone = sources.len() == 1 && !derives_type(item) && !ignores_sea_orm;
    sources.retain(|(library, words)| {
        let is_same = own.as_ref().is_some_and(|(_, own)| own == words);
        *library != "sea_orm" || (is_alone && (is_same || !has_as_str))
    });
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
