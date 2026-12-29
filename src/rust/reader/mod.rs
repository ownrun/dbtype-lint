//! Read the checks in the body of a function.

mod amounts;
mod answers;
mod attributes;
mod conditions;
mod texts;

use std::collections::BTreeMap;

use proc_macro2::Span;
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned as _;
use syn::{Expr, ExprCall, FnArg, Meta, Pat, Path as SynPath, Stmt, Token};

use self::attributes::clean;
use super::model::{FilePath, Function, Reading};
use super::source::{Crate, split_commas};
use super::syntax::{
    ends_with_error, flat, function_key, ident, is_error, last_segment, parameter, place,
    returns_value, strip,
};
use crate::Values;
use crate::report::Unreadable;
use crate::values::rule::Rule;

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
pub(super) struct Reader<'a> {
    source: &'a Crate,
    ty: &'a str,
    path: &'a FilePath,
    names: BTreeMap<String, Name>,
    pub(super) values: Values,
    pub(super) unread: Option<Unreadable>,
    /// Lengths in bytes. They are lengths in characters only if every character is ASCII.
    byte_lengths: Vec<(Rule, Span)>,
    /// The function returns the type and not only an answer.
    pub(super) is_maker: bool,
    in_either: bool,
    /// The functions on the way here. One that calls itself has no end.
    open: Vec<&'a Function>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(source: &'a Crate, ty: &'a str, path: &'a FilePath, values: Values) -> Self {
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

    pub(super) fn refuse<T>(&self, span: Span, what: &str) -> Result<T, Unreadable> {
        Err(Unreadable {
            what: what.to_owned(),
            place: place(self.path, span),
        })
    }

    pub(super) fn skip(&mut self, err: Unreadable) {
        self.unread.get_or_insert(err);
    }

    fn add(&mut self, more: &Values) {
        self.values = self.values.and(more);
    }

    pub(super) fn options(
        &self,
        attribute: &Meta,
    ) -> Result<Punctuated<Meta, Token![,]>, Unreadable> {
        let Meta::List(list) = attribute else {
            return self.refuse(attribute.span(), "cannot read these options");
        };
        list.parse_args_with(Punctuated::parse_terminated)
            .or_else(|err| self.refuse(err.span(), "cannot read these options"))
    }

    pub(super) fn finish(mut self) -> Result<Reading, Unreadable> {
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

    pub(super) fn follow(&mut self, function: &Function) -> Result<(), Unreadable> {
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
}
