//! Conditions on the whole value, on its first character, or on a part of it.

use proc_macro2::Span;
use quote::ToTokens;
use regex_syntax::hir::{Hir, Look};
use syn::spanned::Spanned as _;
use syn::{BinOp, Expr, ExprMethodCall, Lit, Pat, UnOp};

use super::attributes::clean;
use super::{Name, Reader};
use crate::Values;
use crate::report::Unreadable;
use crate::rust::model::Reading;
use crate::rust::syntax::{flat, ident, matches_arguments, strip};
use crate::values::bytes::Bytes;
use crate::values::pattern::Pattern;
use crate::values::rule::{Rule, Set};

impl<'a> Reader<'a> {
    /// `let Some((before, after)) = s.split_once('@') else { ... }`
    pub(super) fn take_parts(
        &mut self,
        parts: &syn::PatTuple,
        value: &Expr,
    ) -> Result<(), Unreadable> {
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

    pub(super) fn part_reading(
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

    pub(super) fn take_first(
        &mut self,
        name: Option<&Pat>,
        value: &Expr,
    ) -> Result<(), Unreadable> {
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

    pub(super) fn check(&mut self, condition: &Expr, answer: bool) {
        let more = self.condition(condition, answer);
        self.add(&more);
    }

    /// The values where the condition has this answer, or more if a part cannot be read.
    pub(super) fn condition(&mut self, expr: &Expr, answer: bool) -> Values {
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
