//! Read the rules of a type or a column, such as `CHECK (length(value) < 9)`.

mod patterns;

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    BinaryOperator, DataType, Expr, InTarget, Spanned as _, UnaryOperator, Value, visit_expressions,
};

use crate::report::Unreadable;
use crate::sql::database::{Collation, Database};
use crate::sql::place;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::class;
use crate::values::pattern::Pattern;
use crate::values::rule::{Rule, Set};

/// Reads the rules of a type or a column.
pub(super) struct Reader<'a> {
    pub(super) path: &'a Arc<Path>,
    pub(super) value: &'a str,
    /// Why the rule can be read only if every character is ASCII.
    pub(super) ascii_only: &'a RefCell<Option<Unreadable>>,
    /// Where `$` accepts a line end after the text.
    pub(super) line_end: &'a RefCell<Option<Unreadable>>,
    pub(super) takes_line: bool,
    pub(super) database: Database,
    pub(super) collation: Collation,
}

impl Reader<'_> {
    fn needs_ascii(&self, expr: &Expr, what: &str) {
        *self.ascii_only.borrow_mut() = Some(Unreadable {
            what: what.to_owned(),
            place: place(self.path, expr.span()),
        });
    }

    pub(super) fn refuse<T>(&self, expr: &Expr, what: impl Into<String>) -> Result<T, Unreadable> {
        Err(Unreadable {
            what: what.into(),
            place: place(self.path, expr.span()),
        })
    }

    /// Compare the expression with a form that calls the value `value`. pg_dump adds casts to text, which change nothing.
    fn is(&self, expr: &Expr, form: &str) -> bool {
        // No form has these, and writing out a long rule again for each of its parts takes minutes.
        if is_joined(bare(expr)) {
            return false;
        }
        let plain = |text: &str| {
            let text = text
                .to_lowercase()
                .replace([' ', '(', ')', '"', '`', '[', ']'], "");
            text.replace("::text", "").replace("::charactervarying", "")
        };
        plain(&bare(expr).to_string()) == plain(&form.replace("value", self.value))
    }

    /// What `trim` takes away.
    fn space(&self) -> Set {
        let all = (self.database == Database::Cockroach).then(|| class(r"\s"));
        all.flatten().unwrap_or_else(space)
    }

    fn is_length(&self, expr: &Expr) -> bool {
        if self.is(expr, "octet_length(value)") {
            self.needs_ascii(expr, "this counts bytes, not characters");
            return true;
        }
        if self.database.is_mysql() && self.is(expr, "length(value)") {
            self.needs_ascii(expr, "MySQL counts bytes here, not characters");
            return true;
        }
        self.is(expr, "char_length(value)")
            || self.is(expr, "character_length(value)")
            || self.is(expr, "length(value)")
    }

    fn is_any(&self, expr: &Expr, forms: &[&str]) -> bool {
        forms.iter().any(|form| self.is(expr, form))
    }

    /// Without the spaces at both ends. `pg_dump` writes the last form for `trim(value)`.
    fn is_trimmed(&self, expr: &Expr) -> bool {
        self.is_any(expr, &["btrim(value)", "trim(value)", "trim(both value)"])
    }

    fn is_trimmed_length(&self, expr: &Expr) -> bool {
        let forms = ["length", "char_length", "octet_length"];
        let is = |form: &str, trim: &str| self.is(expr, &format!("{form}({trim}(value))"));
        forms
            .iter()
            .any(|form| is(form, "btrim") || is(form, "trim") || is(form, "trim(both"))
    }

    /// Letters in a rule accept other capitals too, so it is not what it says.
    fn needs_capitals(&self, expr: &Expr, text: &str) -> Result<(), Unreadable> {
        if self.collation.ignores_capitals && text.chars().any(char::is_alphabetic) {
            return self.refuse(expr, "the database ignores capitals in this rule");
        }
        Ok(())
    }

    fn listed(&self, words: impl IntoIterator<Item = String>) -> Rule {
        match self.collation.is_loose() {
            true => Rule::loosely_listed(words),
            false => Rule::listed(words),
        }
    }

    pub(super) fn text(&self, expr: &Expr) -> Result<String, Unreadable> {
        match bare(expr) {
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(text) => Ok(text.clone()),
                Value::DoubleQuotedString(text) if self.database.is_mysql() => Ok(text.clone()),
                other => self.refuse(expr, format!("expected a text, found {other}")),
            },
            // SQLite takes "a" for a text if there is no such column.
            Expr::Identifier(word)
                if self.database == Database::Sqlite
                    && word.quote_style == Some('"')
                    && !word.value.eq_ignore_ascii_case(self.value) =>
            {
                Ok(word.value.clone())
            }
            other => self.refuse(expr, format!("expected a text, found {other}")),
        }
    }

    /// `typeof(value) = 'text'`, which holds for every value of the column.
    fn is_type_of(&self, expr: &Expr, names: &[&str]) -> bool {
        match expr {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } if self.database == Database::Sqlite && self.is(left, "typeof(value)") => self
                .text(right)
                .is_ok_and(|name| names.contains(&name.as_str())),
            _ => false,
        }
    }

    fn array(&self, expr: &Expr) -> Result<Vec<String>, Unreadable> {
        match bare(expr) {
            Expr::Array(words) => words.elem.iter().map(|word| self.text(word)).collect(),
            _ => {
                // `'{a,b}'::text[]`, as long as nothing in it has quotes.
                let list = self.text(expr)?;
                let inner = list
                    .strip_prefix('{')
                    .and_then(|list| list.strip_suffix('}'));
                let words: Option<Vec<_>> = inner.map(|inner| {
                    let words = inner.split(',').map(str::trim);
                    words.map(str::to_owned).collect()
                });
                let is_plain = |word: &String| {
                    let is_null = word.eq_ignore_ascii_case("null");
                    !word.is_empty() && !is_null && !word.contains(['"', '\\', '{', '}'])
                };
                words
                    .filter(|words| words.iter().all(is_plain))
                    .map_or_else(|| self.refuse(expr, "expected a list of texts"), Ok)
            }
        }
    }

    /// Every other text. Some collations also take `'a '` for `'a'`.
    fn except(&self, words: Vec<String>) -> Rule {
        if !self.collation.ignores_last_spaces {
            return Rule::except(words);
        }
        let patterns = words.iter().filter_map(|word| {
            let pattern = format!("^{} *$", regex_syntax::escape(word));
            Pattern::new(&regex_syntax::parse(&pattern).ok()?)
        });
        patterns.fold(Rule::except(words.clone()), |rule, pattern| {
            rule.and(&Rule::pattern(pattern, false))
        })
    }

    fn number(&self, expr: &Expr) -> Result<usize, Unreadable> {
        expr.to_string()
            .parse()
            .or_else(|_not_a_number| self.refuse(expr, format!("expected a number, found {expr}")))
    }

    pub(super) fn amount(&self, expr: &Expr) -> Result<i128, Unreadable> {
        // pg_dump writes a large or negative number as '-5'::integer.
        let plain = match expr {
            Expr::Nested(inner) => return self.amount(inner),
            Expr::Cast { expr: inner, .. } => return self.amount(inner),
            // mysqldump writes `-(5)`.
            Expr::UnaryOp {
                op: UnaryOperator::Minus,
                expr: inner,
            } if matches!(**inner, Expr::Nested(_)) => {
                let negative = self.amount(inner)?.checked_neg();
                return negative.map_or_else(|| self.refuse(expr, "this number is too large"), Ok);
            }
            _ => expr.to_string().replace(['\'', ' '], ""),
        };
        plain.parse().or_else(|_not_a_number| {
            self.refuse(expr, format!("expected a whole number, found {expr}"))
        })
    }

    /// The byte in `'\x02'`.
    fn byte(&self, expr: &Expr) -> Result<u8, Unreadable> {
        let plain = match expr {
            Expr::Nested(inner)
            | Expr::Cast {
                expr: inner,
                data_type: DataType::Bytea,
                ..
            } => return self.byte(inner),
            other => self.text(other)?,
        };
        match plain.strip_prefix("\\x").map(str::as_bytes) {
            Some([_, _]) => u8::from_str_radix(&plain[2..], 16).ok(),
            _ => None,
        }
        .map_or_else(
            || self.refuse(expr, "expected one byte, such as '\\x02'"),
            Ok,
        )
    }

    /// The rules that `OR` joins, without `value IS NULL`. They are about the values that are there.
    fn either<'e>(&self, expr: &'e Expr) -> Vec<&'e Expr> {
        let (mut parts, mut rest) = (Vec::new(), vec![expr]);
        while let Some(expr) = rest.pop() {
            match expr {
                Expr::BinaryOp {
                    left,
                    op: BinaryOperator::Or,
                    right,
                } => rest.extend([&**right, &**left]),
                _ => parts.push(expr),
            }
        }
        let is_null = |part: &&Expr| self.is(part, "valueisnull");
        if !parts.iter().all(is_null) {
            parts.retain(|part| !is_null(part));
        }
        parts
    }

    /// Read a rule about the length or the first byte.
    pub(super) fn bytes(&self, expr: &Expr) -> Result<Bytes, Unreadable> {
        let parts = self.either(expr);
        let [expr] = parts[..] else {
            let mut parts = parts.into_iter().map(|part| self.bytes(part));
            let none = Bytes::length(&Amounts::new([]));
            return parts.try_fold(none, |all, part| Ok(all.or(&part?)));
        };
        if let Some(plain) = without_not(expr) {
            return self.bytes(&plain);
        }
        use BinaryOperator as Op;
        // The last two are the same function without the words of the standard.
        let is_first = |expr: &Expr| {
            [
                "substring(value from 1 for 1)",
                "substring(value, 1, 1)",
                "substr(value, 1, 1)",
            ]
            .iter()
            .any(|form| self.is(expr, form))
        };
        match expr {
            Expr::Nested(inner) => self.bytes(inner),
            _ if self.is_type_of(expr, &["blob"]) => Ok(Bytes::any()),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self.bytes(left)?.and(&self.bytes(right)?)),
            Expr::BinaryOp {
                left,
                op: op @ (Op::Eq | Op::NotEq),
                right,
            } if is_first(left) => Ok(Bytes::starts_with(self.byte(right)?, *op == Op::Eq)),
            _ => {
                let length = ["octet_length(value)", "length(value)"];
                Ok(Bytes::length(&self.amounts(expr, &length)?))
            }
        }
    }

    /// Read a rule about a number, or about a length in bytes.
    pub(super) fn amounts(&self, expr: &Expr, subject: &[&str]) -> Result<Amounts, Unreadable> {
        let parts = self.either(expr);
        let [expr] = parts[..] else {
            let parts = parts.into_iter().map(|part| self.amounts(part, subject));
            let parts: Vec<_> = parts.collect::<Result<_, _>>()?;
            return Ok(Amounts::new(parts.iter().flat_map(Amounts::ranges)));
        };
        if let Some(plain) = without_not(expr) {
            return self.amounts(&plain, subject);
        }
        use BinaryOperator as Op;
        let is_subject = |expr: &Expr| subject.iter().any(|form| self.is(expr, form));
        let any_of = |values: &[Expr]| {
            let values = values.iter().map(|value| self.amount(value));
            let values: Vec<_> = values.collect::<Result<_, _>>()?;
            Ok(Amounts::new(values.into_iter().map(|value| (value, value))))
        };
        match expr {
            Expr::Nested(inner) => self.amounts(inner, subject),
            _ if self.is_type_of(expr, &["integer"]) => Ok(Amounts::new([(i128::MIN, i128::MAX)])),
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self
                .amounts(left, subject)?
                .and(&self.amounts(right, subject)?)),
            Expr::BinaryOp { left, op, right } if is_subject(left) => {
                let limit = self.amount(right)?;
                match op {
                    Op::LtEq => Ok(Amounts::to(limit)),
                    Op::Lt => Ok(Amounts::to(limit.saturating_sub(1))),
                    Op::GtEq => Ok(Amounts::from(limit)),
                    Op::Gt => Ok(Amounts::from(limit.saturating_add(1))),
                    Op::Eq => Ok(Amounts::one(limit)),
                    Op::NotEq => Ok(Amounts::except(limit)),
                    _ => self.refuse(expr, "cannot read this rule"),
                }
            }
            Expr::Between {
                expr: inner,
                negated: false,
                low,
                high,
            } if is_subject(inner) => Ok(Amounts::new([(self.amount(low)?, self.amount(high)?)])),
            Expr::In {
                expr: inner,
                target: InTarget::List(values),
                negated: false,
                ..
            } if is_subject(inner) => any_of(values),
            // pg_dump writes IN like this.
            Expr::AnyOp {
                left,
                compare_op: Op::Eq,
                right,
                ..
            } if is_subject(left) => match bare(right) {
                Expr::Array(values) => any_of(&values.elem),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            Expr::In {
                expr: inner,
                target: InTarget::List(values),
                negated: true,
                ..
            } if is_subject(inner) => Ok(any_of(values)?.not()),
            Expr::AllOp {
                left,
                compare_op: Op::NotEq,
                right,
            } if is_subject(left) => match bare(right) {
                Expr::Array(values) => Ok(any_of(&values.elem)?.not()),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            // A missing value is never compared.
            Expr::IsNotNull(inner) if self.is(inner, "value") => {
                Ok(Amounts::new([(i128::MIN, i128::MAX)]))
            }
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    pub(super) fn read(&self, expr: &Expr) -> Result<Rule, Unreadable> {
        let parts = self.either(expr);
        let [expr] = parts[..] else {
            let parts = parts.into_iter().map(|part| self.read(part));
            return Ok(Rule::one_of(parts.collect::<Result<Vec<_>, _>>()?));
        };
        if let Some(plain) = without_not(expr) {
            return self.read(&plain);
        }
        use BinaryOperator as Op;
        match expr {
            Expr::Nested(inner) => self.read(inner),
            _ if self.is_type_of(expr, &["text"]) => Ok(Rule::any()),
            // Something else than spaces.
            Expr::BinaryOp { left, op, right } if self.is_trimmed_length(left) => {
                match (op, self.number(right)?) {
                    (Op::Gt | Op::NotEq, 0) | (Op::GtEq, 1) => Ok(Rule::beyond(self.space())),
                    _ => self.refuse(expr, "cannot read this rule"),
                }
            }
            Expr::BinaryOp {
                left,
                op: Op::And,
                right,
            } => Ok(self.read(left)?.and(&self.read(right)?)),
            Expr::IsNotNull(inner) if self.is(inner, "value") => Ok(Rule::any()),
            Expr::Like {
                negated,
                any: false,
                expr: subject,
                pattern,
                escape_char: None,
            } if self.is(subject, "value") => self.like(pattern, !negated),
            Expr::RLike {
                negated,
                expr: subject,
                pattern,
                ..
            } if self.database.is_mysql() && self.is(subject, "value") => {
                self.regexp(pattern, !negated, false)
            }
            // MySQL writes `REGEXP` and `NOT REGEXP` like this.
            Expr::Function(call) => self.regexp_like(expr, call, true),
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr: inner,
            } => match bare(inner) {
                Expr::Function(call) => self.regexp_like(expr, call, false),
                _ => self.refuse(expr, "cannot read this rule"),
            },
            // At least one character is the same in bytes.
            Expr::BinaryOp { left, op, right }
                if self.is_any(left, &["length(value)", "octet_length(value)"])
                    && matches!(
                        (op, self.number(right)),
                        (Op::Gt, Ok(0)) | (Op::GtEq, Ok(1))
                    ) =>
            {
                Ok(Rule::length(1, None))
            }
            Expr::BinaryOp { left, op, right } if self.is_length(left) => {
                self.length(expr, op, right)
            }
            Expr::Between {
                expr: subject,
                negated: false,
                low,
                high,
            } if self.is_length(subject) => {
                Ok(Rule::length(self.number(low)?, Some(self.number(high)?)))
            }
            Expr::In {
                expr: subject,
                target: InTarget::List(words),
                negated,
                ..
            } if self.is(subject, "value") => {
                let words: Vec<_> = words
                    .iter()
                    .map(|word| self.text(word))
                    .collect::<Result<_, _>>()?;
                Ok(if *negated {
                    self.needs_capitals(expr, &words.concat())?;
                    self.except(words)
                } else {
                    self.listed(words)
                })
            }
            // pg_dump writes IN and NOT IN like this.
            Expr::AnyOp {
                left,
                compare_op: Op::Eq,
                right,
                ..
            } if self.is(left, "value") => Ok(Rule::listed(self.array(right)?)),
            Expr::AllOp {
                left,
                compare_op: Op::NotEq,
                right,
            } if self.is(left, "value") => Ok(self.except(self.array(right)?)),
            Expr::BinaryOp { left, op, right } if self.is(left, "value") => {
                self.comparison(expr, op, right)
            }
            // `lower(value) = value`
            Expr::BinaryOp {
                left,
                op: Op::Eq,
                right,
            } if self.is(right, "value") => self.comparison(expr, &Op::Eq, left),
            Expr::BinaryOp {
                left,
                op: Op::NotEq,
                right,
            } if self.is_trimmed(left) && self.is(right, "''") => Ok(Rule::beyond(self.space())),
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// The rest of a rule such as `length(value) < 9`.
    fn length(&self, expr: &Expr, op: &BinaryOperator, right: &Expr) -> Result<Rule, Unreadable> {
        use BinaryOperator as Op;
        let limit = self.number(right)?;
        match op {
            Op::LtEq => Ok(Rule::length(0, Some(limit))),
            Op::Lt if limit > 0 => Ok(Rule::length(0, Some(limit - 1))),
            Op::GtEq => Ok(Rule::length(limit, None)),
            Op::Gt => Ok(Rule::length(limit.saturating_add(1), None)),
            Op::Eq => Ok(Rule::length(limit, Some(limit))),
            Op::NotEq if limit == 0 => Ok(Rule::length(1, None)),
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// The rest of a rule that starts with the value itself, such as `value <> ''`.
    fn comparison(
        &self,
        expr: &Expr,
        op: &BinaryOperator,
        right: &Expr,
    ) -> Result<Rule, Unreadable> {
        use BinaryOperator as Op;
        match op {
            Op::Glob => self.glob(right, true),
            Op::PGRegexNotMatch if self.database == Database::Sqlite => self.glob(right, false),
            Op::PGRegexMatch => self.pattern(right, true),
            Op::PGRegexNotMatch => self.pattern(right, false),
            // `'a ' = 'a'` holds where spaces at the end do not count.
            Op::Eq if self.is_trimmed(right) && !self.collation.ignores_last_spaces => {
                Ok(Rule::trimmed(&self.space()))
            }
            // pg_dump writes LIKE like this.
            Op::PGLikeMatch => self.like(right, true),
            Op::PGNotLikeMatch => self.like(right, false),
            // MariaDB writes `lcase` and `ucase` into a dump.
            Op::Eq if self.is_any(right, &["lower(value)", "lcase(value)"]) => {
                self.needs_capitals(expr, "lower")?;
                self.needs_ascii(
                    expr,
                    "lower() depends on the Unicode version of the database",
                );
                Ok(Rule::every(Set::of(|c| !c.is_ascii_uppercase())))
            }
            Op::Eq if self.is_any(right, &["upper(value)", "ucase(value)"]) => {
                self.needs_capitals(expr, "upper")?;
                self.needs_ascii(
                    expr,
                    "upper() depends on the Unicode version of the database",
                );
                Ok(Rule::every(Set::of(|c| !c.is_ascii_lowercase())))
            }
            Op::Eq => Ok(self.listed([self.text(right)?])),
            Op::NotEq => Ok(match self.text(right)? {
                text if text.is_empty() && self.collation.ignores_last_spaces => {
                    Rule::beyond(self.space())
                }
                text if text.is_empty() => Rule::length(1, None),
                text => {
                    self.needs_capitals(expr, &text)?;
                    self.except(vec![text])
                }
            }),
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }
}

/// The same rule without `NOT` in front of it, as each database writes that in its own way.
/// shortcut: not for a rule of very many parts, as each step copies all that is below it. Change the
/// rule in place when somebody has such a rule.
// Inside the functions that call themselves it would take much of the stack.
#[inline(never)]
fn without_not(expr: &Expr) -> Option<Box<Expr>> {
    let opposite = match expr {
        Expr::UnaryOp {
            op: UnaryOperator::Not,
            expr: inner,
        } if !matches!(bare(inner), Expr::Function(_)) && parts(inner) <= 200 => opposite(inner),
        Expr::Between { negated: true, .. } => opposite(&opposite(expr)?),
        _ => None,
    };
    opposite.map(Box::new)
}

const fn is_joined(expr: &Expr) -> bool {
    use BinaryOperator::{And, Or};
    matches!(expr, Expr::BinaryOp { op: And | Or, .. })
}

/// How many rules `AND` and `OR` join.
fn parts(expr: &Expr) -> usize {
    let mut count = 1;
    let _ = visit_expressions(expr, |expr| {
        count += usize::from(is_joined(expr));
        ControlFlow::<()>::Continue(())
    });
    count
}

/// The rule that takes every value that this one refuses. A missing value is never compared.
fn opposite(expr: &Expr) -> Option<Expr> {
    use BinaryOperator as Op;
    let mut other = expr.clone();
    match &mut other {
        Expr::Nested(inner) => **inner = opposite(inner)?,
        Expr::BinaryOp { left, op, right } if matches!(op, Op::And | Op::Or) => {
            **left = Expr::Nested(Box::new(opposite(left)?));
            **right = Expr::Nested(Box::new(opposite(right)?));
            *op = if *op == Op::And { Op::Or } else { Op::And };
        }
        Expr::BinaryOp { op, .. } => {
            *op = match op {
                Op::Eq => Op::NotEq,
                Op::NotEq => Op::Eq,
                Op::Lt => Op::GtEq,
                Op::GtEq => Op::Lt,
                Op::Gt => Op::LtEq,
                Op::LtEq => Op::Gt,
                Op::PGLikeMatch => Op::PGNotLikeMatch,
                Op::PGNotLikeMatch => Op::PGLikeMatch,
                // `!~` stands for `NOT GLOB` in SQLite.
                Op::PGRegexMatch | Op::Glob => Op::PGRegexNotMatch,
                _ => return None,
            };
        }
        Expr::Like {
            negated,
            any: false,
            ..
        }
        | Expr::RLike { negated, .. }
        | Expr::In { negated, .. } => {
            *negated = !*negated;
        }
        Expr::Between { negated, .. } if *negated => *negated = false,
        Expr::Between {
            expr, low, high, ..
        } => {
            let outside = |op: Op, limit: &Expr| {
                Box::new(Expr::BinaryOp {
                    left: expr.clone(),
                    op,
                    right: Box::new(limit.clone()),
                })
            };
            return Some(Expr::BinaryOp {
                left: outside(Op::Lt, low),
                op: Op::Or,
                right: outside(Op::Gt, high),
            });
        }
        Expr::IsNull(inner) => return Some(Expr::IsNotNull(inner.clone())),
        Expr::IsNotNull(inner) => return Some(Expr::IsNull(inner.clone())),
        Expr::AnyOp {
            left,
            compare_op: Op::Eq,
            right,
            ..
        } => {
            return Some(Expr::AllOp {
                left: left.clone(),
                compare_op: Op::NotEq,
                right: right.clone(),
            });
        }
        Expr::UnaryOp {
            op: UnaryOperator::Not,
            expr,
        } => return Some((**expr).clone()),
        Expr::Function(_) => {
            return Some(Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr: Box::new(expr.clone()),
            });
        }
        _ => return None,
    }
    Some(other)
}

/// The expression without brackets, casts to text and the character set of a text.
fn bare(expr: &Expr) -> &Expr {
    match expr {
        Expr::Nested(inner) | Expr::Prefixed { value: inner, .. } => bare(inner),
        Expr::Cast {
            expr: inner,
            data_type,
            ..
        } if is_text_cast(data_type) => bare(inner),
        _ => expr,
    }
}

fn space() -> Set {
    Set::new([(0x20, 0x20)])
}

/// A cast that changes nothing. One with a length could cut the text.
fn is_text_cast(data_type: &DataType) -> bool {
    let name = data_type.to_string().to_lowercase();
    [
        "text",
        "text[]",
        "character varying",
        "character varying[]",
        "varchar",
        "varchar[]",
    ]
    .contains(&name.as_str())
}
