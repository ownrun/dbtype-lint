//! A condition about a value, and the values that pass it.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::{Literal, values_of};
use crate::report::{Place, Unreadable};
use crate::values::amount::Amounts;
use crate::values::checks::Eval;
use crate::values::rule::{Rule, Set};

/// A condition about the value.
#[derive(Debug, Clone)]
pub enum Test {
    Always,
    Never,
    Not(Box<Test>),
    Both(Box<Test>, Box<Test>),
    Either(Box<Test>, Box<Test>),
    /// The values with the answer yes, and those with the answer no.
    Is(Values, Values),
    /// The values with the answer yes. The others are not known.
    Only(Values, Unreadable),
    /// A length, and how many of its units a character has at most.
    Length(Amounts, i128, Place),
    Unread(Unreadable),
}

impl Test {
    pub fn not(self) -> Self {
        match self {
            Self::Always => Self::Never,
            Self::Never => Self::Always,
            Self::Not(inner) => *inner,
            other => Self::Not(Box::new(other)),
        }
    }

    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Never, _) | (_, Self::Never) => Self::Never,
            (Self::Always, one) | (one, Self::Always) => one,
            (one, two) => Self::Both(Box::new(one), Box::new(two)),
        }
    }

    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Always, _) | (_, Self::Always) => Self::Always,
            (Self::Never, one) | (one, Self::Never) => one,
            (one, two) => Self::Either(Box::new(one), Box::new(two)),
        }
    }

    pub fn number(amounts: &Amounts) -> Self {
        Self::Is(
            Values::Number(amounts.clone()),
            Values::Number(amounts.not()),
        )
    }

    /// The length in characters.
    pub fn length(amounts: &Amounts) -> Self {
        Self::texts(Rule::lengths(amounts), Rule::lengths(&amounts.not()))
    }

    /// The length in bytes or in units of UTF-16. Whether a text is empty does not depend on them.
    pub fn units(amounts: Amounts, most: i128, place: Place) -> Self {
        let is_same = |(from, to): (i128, i128)| from <= 1 && (to <= 0 || to == i128::MAX);
        if amounts.ranges().all(is_same) {
            return Self::length(&amounts);
        }
        Self::Length(amounts, most, place)
    }

    pub fn texts(yes: Rule, no: Rule) -> Self {
        Self::Is(Values::Text(yes), Values::Text(no))
    }

    pub fn listed(all: &BTreeSet<Literal>) -> Option<Self> {
        Some(match values_of(all)? {
            Values::Number(amounts) => Self::number(&amounts),
            _ => {
                let words = all.iter().filter_map(|one| one.clone().text());
                let words: Vec<_> = words.collect();
                Self::texts(Rule::listed(words.clone()), Rule::except(words))
            }
        })
    }

    /// Whether every character is in the set.
    pub fn every(set: &Set) -> Self {
        Self::texts(Rule::every(set.clone()), Rule::beyond(set.clone()))
    }

    /// The values with this answer, or more if a part cannot be read.
    pub(super) fn values(&self, answer: bool, eval: &Eval<'_>) -> Values {
        let refuse = |err: &Unreadable| {
            eval.unread
                .set(eval.unread.take().or_else(|| Some(err.clone())));
            eval.all.all()
        };
        let known = |values: &Values| match values.kind() == eval.all.kind() {
            true => values.clone(),
            false => refuse(&Unreadable {
                what: "this compares texts with numbers".to_owned(),
                place: eval.place.clone(),
            }),
        };
        match self {
            Self::Always | Self::Never if matches!(self, Self::Always) == answer => eval.all.all(),
            Self::Always | Self::Never => eval.all.none(),
            Self::Not(inner) => inner.values(!answer, eval),
            Self::Both(one, two) | Self::Either(one, two) => {
                let (one, two) = (one.values(answer, eval), two.values(answer, eval));
                match matches!(self, Self::Both(..)) == answer {
                    true => one.and(&two),
                    false => one.or(&two),
                }
            }
            Self::Is(yes, no) => known(if answer { yes } else { no }),
            Self::Only(yes, _) if answer => known(yes),
            Self::Only(_, err) | Self::Unread(err) => refuse(err),
            Self::Length(amounts, most, place) => {
                let amounts = if answer {
                    amounts.clone()
                } else {
                    amounts.not()
                };
                if eval.is_ascii {
                    return known(&Values::Text(Rule::lengths(&amounts)));
                }
                eval.length
                    .set(eval.length.take().or_else(|| Some((*most, place.clone()))));
                // A text never has more characters than units.
                let ranges = amounts.ranges().filter(|(_, to)| *to >= 0);
                let ranges =
                    ranges.map(|(from, to)| (from.max(0).saturating_add(most - 1) / most, to));
                known(&Values::Text(Rule::lengths(&Amounts::new(ranges))))
            }
        }
    }
}

/// The numbers for which `x op limit` is true.
pub fn compared_with(op: &str, limit: i128) -> Option<Amounts> {
    Some(match op {
        "==" | "===" => Amounts::one(limit),
        "!=" | "!==" => Amounts::except(limit),
        "<" => Amounts::from(limit).not(),
        "<=" => Amounts::to(limit),
        ">" => Amounts::to(limit).not(),
        ">=" => Amounts::from(limit),
        _ => return None,
    })
}

/// The test for the length of a trimmed text. It can only be read if it asks whether the text is blank.
pub fn trimmed_length(amounts: &Amounts, blank: Test) -> Option<Test> {
    match amounts.and(&Amounts::from(0)) {
        found if found == Amounts::one(0) => Some(blank),
        found if found == Amounts::from(1) => Some(blank.not()),
        _ => None,
    }
}

/// The same comparison with the sides changed.
pub fn turned(op: &str) -> &str {
    match op {
        "<" => ">",
        "<=" => ">=",
        ">" => "<",
        ">=" => "<=",
        same => same,
    }
}
