//! Small questions about a piece of Rust code.

use std::sync::Arc;

use proc_macro2::{Delimiter, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::parse::Parser as _;
use syn::{
    Attribute, Block, Expr, ExprLit, FnArg, GenericArgument, Lit, Pat, Path as SynPath,
    PathArguments, Stmt, Token, Type, UnOp,
};

use super::model::{FilePath, Function};
use crate::report::Place;

pub(super) fn place(path: &FilePath, span: Span) -> Place {
    let (start, end) = (span.start(), span.end());
    let width = if end.line == start.line {
        end.column.saturating_sub(start.column)
    } else {
        usize::from(u16::MAX)
    };
    Place {
        path: Arc::clone(path),
        line: start.line.max(1),
        column: start.column + 1,
        width,
    }
}

pub(super) fn last_segment(path: &SynPath) -> String {
    path.segments
        .last()
        .map(|segment| segment.ident.to_string())
        .unwrap_or_default()
}

pub(super) fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let condition = attribute.meta.to_token_stream().to_string();
        attribute.path().is_ident("cfg")
            && condition
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "test")
            && !condition.contains("not")
    })
}

/// Whether this is a call such as `Ok(...)`.
pub(super) fn is_call(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Call(call)
        if matches!(&*call.func, Expr::Path(path) if path.path.is_ident(name)))
}

pub(super) fn is_err(expr: &Expr) -> bool {
    is_call(expr, "Err")
}

/// The text of `"text"`.
pub(super) fn text_of(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Some(text.value()),
        _ => None,
    }
}

/// Every token, also inside of brackets.
pub(super) fn flat(tokens: TokenStream) -> Vec<String> {
    tokens
        .into_iter()
        .flat_map(|token| match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                let mut all = vec![open.to_owned()];
                all.extend(flat(group.stream()));
                all.push(close.to_owned());
                all
            }
            other => vec![other.to_string()],
        })
        .collect()
}

/// Whether the code can end the function with a value.
pub(super) fn returns_value(code: &impl ToTokens) -> bool {
    let words = flat(code.to_token_stream());
    words.windows(2).any(|pair| match pair {
        [name, next] => name == "return" && !matches!(next.as_str(), "Err" | "None"),
        _ => false,
    })
}

pub(super) fn without_option(ty: &Type) -> &Type {
    let inner = match ty {
        Type::Reference(inner) => Some(&*inner.elem),
        Type::Path(path) => path.path.segments.last().and_then(|last| {
            let PathArguments::AngleBracketed(arguments) = &last.arguments else {
                return None;
            };
            match arguments.args.first() {
                Some(GenericArgument::Type(inner)) if last.ident == "Option" => Some(inner),
                _ => None,
            }
        }),
        _ => None,
    };
    inner.map_or(ty, without_option)
}

pub(super) fn last_word(ty: &Type) -> String {
    match ty {
        Type::Reference(inner) => last_word(&inner.elem),
        Type::Path(path) => last_segment(&path.path),
        _ => String::new(),
    }
}

pub(super) fn function_key(ty: &str, path: &SynPath) -> (String, String) {
    let names: Vec<_> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    match &names[..] {
        [.., owner, name] if owner != "Self" => (owner.clone(), name.clone()),
        [.., name] => (ty.to_owned(), name.clone()),
        [] => (ty.to_owned(), String::new()),
    }
}

pub(super) fn strip(expr: &Expr) -> &Expr {
    match expr {
        Expr::Paren(inner) => strip(&inner.expr),
        Expr::Reference(inner) => strip(&inner.expr),
        Expr::Unary(unary) if matches!(unary.op, UnOp::Deref(_)) => strip(&unary.expr),
        other => other,
    }
}

pub(super) fn ident(expr: &Expr) -> Option<String> {
    match strip(expr) {
        Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
        _ => None,
    }
}

pub(super) fn parameter(function: &Function) -> Option<String> {
    match function.signature.inputs.first()? {
        FnArg::Typed(argument) => match &*argument.pat {
            Pat::Ident(name) => Some(name.ident.to_string()),
            _ => None,
        },
        FnArg::Receiver(_) => None,
    }
}

/// The value and the pattern of `matches!(value, pattern)`.
pub(super) fn matches_arguments(call: &syn::Macro) -> Option<(Expr, Pat)> {
    let parts = |input: syn::parse::ParseStream<'_>| {
        let value: Expr = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Option<Token![,]>>()?;
        Ok((value, pattern))
    };
    parts.parse2(call.tokens.clone()).ok()
}

pub(super) fn last_expr(block: &Block) -> Option<&Expr> {
    match &block.stmts[..] {
        [Stmt::Expr(value, _)] => Some(value),
        _ => None,
    }
}

/// `{ return Err(...); }`, or `None` for `Err(...)`.
pub(super) fn ends_with_error(block: &Block) -> bool {
    let is_none = |expr: &Expr| matches!(expr, Expr::Path(path) if path.path.is_ident("None"));
    let value = match last_expr(block) {
        Some(Expr::Return(value)) => value.expr.as_deref(),
        other => other,
    };
    value.is_some_and(|value| is_none(value) || is_err(value))
}

/// `Err(...)`, `None` or a block that ends with it.
pub(super) fn is_refusal(expr: &Expr) -> bool {
    is_error(expr) || is_err(expr) || matches!(expr, Expr::Path(path) if path.path.is_ident("None"))
}

pub(super) fn is_error(expr: &Expr) -> bool {
    matches!(expr, Expr::Block(block) if ends_with_error(&block.block))
}
