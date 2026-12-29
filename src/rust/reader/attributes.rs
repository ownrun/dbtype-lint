//! The checks and the clean-up of `nutype`, and the checks of `#[validate(...)]`.

use quote::ToTokens;
use syn::spanned::Spanned as _;
use syn::{Block, Expr, Meta, Pat, Stmt};

use super::{Name, Reader};
use crate::Values;
use crate::report::Unreadable;
use crate::rust::attributes::{literal, options};
use crate::rust::syntax::{ident, parameter, place, strip};
use crate::values::amount::Amounts;
use crate::values::checks::{self, Test};
use crate::values::pattern::Pattern;
use crate::values::rule::{Rule, Set};

impl<'a> Reader<'a> {
    /// What a clean-up step of `nutype` leaves unchanged.
    pub(crate) fn clean_up(&self, step: &Meta) -> Result<Rule, Unreadable> {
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
    pub(crate) fn check_step(&mut self, step: &Meta) -> Result<(), Unreadable> {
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

    /// One check of `#[validate(...)]`.
    pub(crate) fn validator(&self, rule: &Meta) -> Result<Test, Unreadable> {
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
}

/// Methods that copy a value as it is.
pub(super) const COPIES: &[&str] = &["to_owned", "to_string", "into", "clone", "into_owned"];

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
pub(super) fn clean(expr: &Expr, is_text: &dyn Fn(&Expr) -> bool) -> Option<Rule> {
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
