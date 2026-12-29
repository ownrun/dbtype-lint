//! Texts, patterns and sets of characters in the code.

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned as _;
use syn::{BinOp, Expr, Lit, Pat, Path as SynPath, RangeLimits, Stmt, UnOp};

use super::Reader;
use crate::report::Unreadable;
use crate::rust::source::one;
use crate::rust::syntax::{function_key, ident, last_segment, matches_arguments, strip};
use crate::values::pattern::Pattern;
use crate::values::rule::{Rule, Set};

impl<'a> Reader<'a> {
    /// A pattern as a text, or a constant or `static` with a `Regex`.
    pub(super) fn regex(&self, expr: &Expr, answer: bool) -> Result<Rule, Unreadable> {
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
    pub(super) fn literal_text(&self, expr: &Expr) -> Option<String> {
        match strip(expr) {
            Expr::Lit(value) => match &value.lit {
                Lit::Str(text) => Some(text.value()),
                _ => None,
            },
            Expr::Path(path) => self.literal_text(self.constant(&path.path)?),
            _ => None,
        }
    }

    pub(super) fn constant(&self, path: &SynPath) -> Option<&'a Expr> {
        let key = function_key(self.ty, path);
        let find = |key: &(String, String)| {
            let found = self.source.constants.get(key)?;
            let (_, value) = one(found, self.path, |(path, value)| (path, value))?;
            Some(value)
        };
        find(&key).or_else(|| find(&(String::new(), key.1.clone())))
    }

    pub(super) fn words(&self, expr: &Expr) -> Result<Vec<String>, Unreadable> {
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
    pub(super) fn test(&self, test: &Expr) -> Result<Set, Unreadable> {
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

    pub(super) fn characters(&self, expr: &Expr, name: &str) -> Result<Set, Unreadable> {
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

    pub(super) fn literal(&self, expr: &Expr) -> Result<u32, Unreadable> {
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
