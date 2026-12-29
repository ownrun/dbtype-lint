//! The end of a function: which values it answers with `Ok`.

use quote::ToTokens;
use syn::spanned::Spanned as _;
use syn::{Expr, Pat, Path as SynPath};

use super::Reader;
use super::attributes::COPIES;
use crate::Values;
use crate::report::Unreadable;
use crate::rust::syntax::{ends_with_error, is_refusal, last_expr};
use crate::values::amount::Amounts;
use crate::values::rule::Rule;

impl<'a> Reader<'a> {
    /// The last line: `Ok(())`, the value in its type, or the answer of another function.
    pub(super) fn answer(&mut self, value: &Expr) -> Result<(), Unreadable> {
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
}
