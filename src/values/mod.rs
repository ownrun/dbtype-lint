//! The values that a type accepts: texts, numbers and bytes.

pub mod amount;
pub mod bytes;
pub(crate) mod checks;
pub mod pattern;
pub mod rule;

use amount::Amounts;
use bytes::Bytes;
use rule::Rule;

/// Which values a type accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    Text(Rule),
    Number(Amounts),
    Bytes(Bytes),
}

impl Values {
    pub(crate) fn without_capitals(&self) -> Self {
        match self {
            Self::Text(rule) => Self::Text(rule.without_capitals()),
            other => other.clone(),
        }
    }

    /// Every ASCII text. In those, each character is one byte.
    pub(crate) fn ascii() -> Self {
        Self::Text(Rule::every(rule::Set::new([(0, 0x7f)])))
    }

    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "a text",
            Self::Number(_) => "a number",
            Self::Bytes(_) => "bytes",
        }
    }

    /// Every value of this kind.
    pub(crate) fn all(&self) -> Self {
        match self {
            Self::Text(_) => Self::Text(Rule::any()),
            Self::Number(_) => Self::Number(Amounts::from(i128::MIN)),
            Self::Bytes(_) => Self::Bytes(Bytes::any()),
        }
    }

    /// No value of this kind.
    pub(crate) fn none(&self) -> Self {
        let none = Amounts::new([]);
        match self {
            Self::Text(_) => Self::Text(Rule::listed([])),
            Self::Number(_) => Self::Number(none),
            Self::Bytes(_) => Self::Bytes(Bytes::length(&none)),
        }
    }

    /// Whether these are single values, and not a range or a pattern.
    pub(crate) fn is_short_list(&self) -> bool {
        const MOST: i128 = 64;
        match self {
            Self::Text(rule) => rule.is_list(),
            Self::Number(amounts) => {
                let mut count = 0_i128;
                amounts.ranges().all(|(from, to)| {
                    count = count.saturating_add(to.saturating_sub(from));
                    count < MOST
                })
            }
            Self::Bytes(_) => false,
        }
    }

    pub(crate) fn is_limited(&self) -> bool {
        self.beyond_missing(&self.all()).is_some()
    }

    /// Both have to be of the same kind.
    pub(crate) fn and(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => Self::Text(a.and(b)),
            (Self::Number(a), Self::Number(b)) => Self::Number(a.and(b)),
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(a.and(b)),
            _ => self.clone(),
        }
    }

    pub(crate) fn or(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => Self::Text(a.or(b)),
            (Self::Number(a), Self::Number(b)) => Self::Number(a.or(b)),
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(a.or(b)),
            _ => self.all(),
        }
    }

    /// A value that the other accepts and this one does not, in words.
    pub(crate) fn beyond_missing(&self, other: &Self) -> Option<String> {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => rule::beyond(b, a).map(|text| rule::quoted(&text)),
            (Self::Number(a), Self::Number(b)) => b.beyond(a).map(|number| number.to_string()),
            (Self::Bytes(a), Self::Bytes(b)) => b.beyond(a),
            _ => Some(other.kind().to_owned()),
        }
    }

    /// Every difference in words. Empty if both accept the same values.
    pub(crate) fn differences(&self, rust: &Self, code: &str) -> Vec<String> {
        match (self, rust) {
            (Self::Text(sql), Self::Text(rust)) => rule::differences(sql, rust, code),
            (Self::Number(sql), Self::Number(rust)) => {
                amount::differences("numbers", sql, rust, code)
            }
            (Self::Bytes(sql), Self::Bytes(rust)) => bytes::differences(sql, rust, code),
            _ => vec![format!(
                "SQL holds {}, {code} holds {}",
                self.kind(),
                rust.kind()
            )],
        }
    }
}
