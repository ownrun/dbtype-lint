//! Numbers in the code, and conditions that compare a number or a length.

use syn::spanned::Spanned as _;
use syn::{BinOp, Expr, Lit, Pat, RangeLimits, UnOp};

use super::Reader;
use crate::Values;
use crate::report::Unreadable;
use crate::rust::accepted::integer;
use crate::rust::syntax::{function_key, matches_arguments, strip};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::rule::Rule;

impl<'a> Reader<'a> {
    /// A comparison of a number, or of the length of a text or of bytes.
    pub(super) fn measure(
        &mut self,
        expr: &Expr,
        answer: bool,
    ) -> Option<Result<Values, Unreadable>> {
        let matched = match expr {
            Expr::Macro(call) if call.mac.path.is_ident("matches") => matches_arguments(&call.mac),
            _ => None,
        };
        let (subject, amounts) = match expr {
            // matches!(len, 1..=20)
            Expr::Macro(_) => {
                let (subject, pattern) = matched.as_ref()?;
                if !self.is_measured(subject) {
                    return None;
                }
                (subject, self.amounts(pattern))
            }
            Expr::Binary(binary) => {
                let left = self.is_measured(&binary.left);
                if !left && !self.is_measured(&binary.right) {
                    return None;
                }
                let (subject, limit) = if left {
                    (&binary.left, &binary.right)
                } else {
                    (&binary.right, &binary.left)
                };
                let amounts = self.amount(limit).and_then(|limit| {
                    let found = match (&binary.op, left) {
                        (BinOp::Gt(_), true) | (BinOp::Lt(_), false) => Amounts::to(limit).not(),
                        (BinOp::Lt(_), true) | (BinOp::Gt(_), false) => Amounts::from(limit).not(),
                        (BinOp::Ge(_), true) | (BinOp::Le(_), false) => Amounts::from(limit),
                        (BinOp::Le(_), true) | (BinOp::Ge(_), false) => Amounts::to(limit),
                        (BinOp::Eq(_), _) => Amounts::one(limit),
                        (BinOp::Ne(_), _) => Amounts::except(limit),
                        _ => return self.refuse(expr.span(), "cannot read this comparison"),
                    };
                    Ok(found)
                });
                (&**subject, amounts)
            }
            // (MIN..=MAX).contains(&len)
            Expr::MethodCall(call) if call.method == "contains" => {
                let (Expr::Range(range), Some(subject)) =
                    (strip(&call.receiver), call.args.first())
                else {
                    return None;
                };
                let subject = strip(subject);
                if !self.is_measured(subject) {
                    return None;
                }
                (subject, self.range(range))
            }
            _ => return None,
        };
        let amounts = match amounts {
            Ok(amounts) if answer => amounts,
            Ok(amounts) => amounts.not(),
            Err(err) => return Some(Err(err)),
        };
        Some(match &self.values {
            Values::Number(_) => Ok(Values::Number(amounts)),
            Values::Bytes(_) => Ok(Values::Bytes(Bytes::length(&amounts))),
            Values::Text(_) => {
                let rule = Rule::lengths(&amounts);
                if !self.is_byte_length(strip(subject)) {
                    return Some(Ok(Values::Text(rule)));
                }
                if self.in_either {
                    return Some(
                        self.refuse(expr.span(), "this counts bytes, SQL counts characters"),
                    );
                }
                self.byte_lengths.push((rule, subject.span()));
                Ok(self.values.all())
            }
        })
    }

    fn range(&self, range: &syn::ExprRange) -> Result<Amounts, Unreadable> {
        let from = match &range.start {
            Some(start) => Amounts::from(self.amount(start)?),
            None => Amounts::from(i128::MIN),
        };
        let to = match (&range.end, &range.limits) {
            (Some(end), RangeLimits::Closed(_)) => Amounts::to(self.amount(end)?),
            (Some(end), RangeLimits::HalfOpen(_)) => {
                Amounts::to(self.amount(end)?.saturating_sub(1))
            }
            (None, _) => Amounts::from(i128::MIN),
        };
        Ok(from.and(&to))
    }

    fn amounts(&self, pattern: &Pat) -> Result<Amounts, Unreadable> {
        match pattern {
            Pat::Or(cases) => {
                let mut all = cases.cases.iter().map(|case| self.amounts(case));
                let first = all.next().unwrap_or_else(|| Ok(Amounts::from(0).not()))?;
                all.try_fold(first, |all, case| Ok(all.or(&case?)))
            }
            Pat::Paren(inner) => self.amounts(&inner.pat),
            Pat::Lit(value) => Ok(Amounts::one(self.amount(&Expr::Lit(value.clone()))?)),
            Pat::Range(range) => self.range(range),
            _ => self.refuse(pattern.span(), "cannot read this pattern"),
        }
    }

    fn is_measured(&self, expr: &Expr) -> bool {
        let expr = strip(expr);
        match self.values {
            Values::Number(_) => self.is_value(expr),
            Values::Bytes(_) => self.is_byte_length(expr),
            Values::Text(_) => self.is_byte_length(expr) || self.is_length(expr),
        }
    }

    pub(super) fn number(&self, expr: &Expr) -> Result<usize, Unreadable> {
        let amount = self.amount(expr)?;
        usize::try_from(amount).or_else(|_negative| self.refuse(expr.span(), "expected a length"))
    }

    pub(crate) fn amount(&self, expr: &Expr) -> Result<i128, Unreadable> {
        let found = match expr {
            Expr::Unary(minus) if matches!(minus.op, UnOp::Neg(_)) => {
                return self.amount(&minus.expr).map(|amount| -amount);
            }
            Expr::Lit(value) => match &value.lit {
                Lit::Int(number) => number.base10_parse().ok(),
                _ => None,
            },
            Expr::Paren(inner) => return self.amount(&inner.expr),
            Expr::Cast(inner) => return self.amount(&inner.expr),
            Expr::Binary(sum) => {
                let (left, right) = (self.amount(&sum.left)?, self.amount(&sum.right)?);
                match sum.op {
                    BinOp::Add(_) => left.checked_add(right),
                    BinOp::Sub(_) => left.checked_sub(right),
                    BinOp::Mul(_) => left.checked_mul(right),
                    BinOp::Shl(_) => u32::try_from(right)
                        .ok()
                        .filter(|by| *by < 64)
                        .and_then(|by| left.checked_mul(1 << by)),
                    _ => None,
                }
            }
            Expr::Path(path) => match self.constant(&path.path) {
                Some(value) => return self.amount(value),
                // u32::MAX
                None => {
                    let (ty, name) = function_key(self.ty, &path.path);
                    integer(&ty).and_then(|all| match name.as_str() {
                        "MAX" => all.last(),
                        "MIN" => all.first(),
                        _ => None,
                    })
                }
            },
            _ => None,
        };
        found.map_or_else(|| self.refuse(expr.span(), "cannot find this number"), Ok)
    }
}
