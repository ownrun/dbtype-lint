//! The common form of a text rule. Both languages are read into it. `first_difference` compares two
//! rules exactly. `normal` only helps to describe a difference.

mod difference;
mod search;
mod set;

use std::collections::BTreeSet;

use crate::values::amount::Amounts;
use crate::values::pattern::Pattern;

pub use difference::{differences, quoted};
pub use search::{beyond, first_difference};
pub use set::Set;

/// Which texts a type accepts: those that fit at least one case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule(Vec<Case>);

/// All conditions must hold.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    min: usize,
    max: Option<usize>,
    /// The first character.
    first: Set,
    /// Every character after the first.
    rest: Set,
    /// The last character, which can be the first one too.
    last: Set,
    /// The text needs a character outside each of these sets, for example one that is not a space.
    beyond: Vec<Set>,
    /// A closed list of texts.
    listed: Option<BTreeSet<String>>,
    except: BTreeSet<String>,
    /// Patterns that say more than the fields above, and whether the text has to match them.
    patterns: Vec<(Pattern, bool)>,
    splits: Vec<Split>,
}

/// The text has the character, and both parts around the first one fit their rule.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Split {
    at: char,
    before: Rule,
    after: Rule,
}

impl Rule {
    pub fn any() -> Self {
        Case::any().into()
    }

    pub fn length(min: usize, max: Option<usize>) -> Self {
        Case {
            min,
            max,
            ..Case::any()
        }
        .into()
    }

    /// One of these lengths.
    pub fn lengths(amounts: &Amounts) -> Self {
        let cases = amounts
            .ranges()
            .filter(|(_, to)| *to >= 0)
            .map(|(from, to)| Case {
                min: usize::try_from(from.max(0)).unwrap_or(usize::MAX),
                // A length that does not fit is no limit.
                max: u32::try_from(to).ok().map(|to| to as usize),
                ..Case::any()
            });
        Self(cases.collect())
    }

    /// The same rule, but also for shorter texts.
    pub fn without_shortest(&self) -> Self {
        let cases = self.0.iter().cloned();
        Self(cases.map(|case| Case { min: 0, ..case }).collect())
    }

    pub fn first(first: Set) -> Self {
        Case {
            first,
            ..Case::any()
        }
        .into()
    }

    pub fn rest(rest: Set) -> Self {
        Case {
            rest,
            ..Case::any()
        }
        .into()
    }

    pub fn last(last: Set) -> Self {
        Case {
            last,
            ..Case::any()
        }
        .into()
    }

    pub fn every(set: Set) -> Self {
        Self::first(set.clone()).and(&Self::rest(set))
    }

    /// No character of the set at the start or the end.
    pub fn trimmed(set: &Set) -> Self {
        Self::first(set.not()).and(&Self::last(set.not()))
    }

    pub fn beyond(set: Set) -> Self {
        Case {
            beyond: vec![set],
            ..Case::any()
        }
        .into()
    }

    pub fn listed(words: impl IntoIterator<Item = String>) -> Self {
        Case {
            listed: Some(words.into_iter().collect()),
            ..Case::any()
        }
        .into()
    }

    pub fn is_list(&self) -> bool {
        self.0.iter().all(|case| case.listed.is_some())
    }

    /// The same with every word in lower case.
    pub fn without_capitals(&self) -> Self {
        let lower = |words: &BTreeSet<String>| words.iter().map(|w| w.to_lowercase()).collect();
        let cases = self.0.iter().map(|case| Case {
            listed: case.listed.as_ref().map(lower),
            except: lower(&case.except),
            ..case.clone()
        });
        Self(cases.collect())
    }

    pub fn except(words: impl IntoIterator<Item = String>) -> Self {
        Case {
            except: words.into_iter().collect(),
            ..Case::any()
        }
        .into()
    }

    pub fn pattern(pattern: Pattern, matches: bool) -> Self {
        Case {
            patterns: vec![(pattern, matches)],
            ..Case::any()
        }
        .into()
    }

    /// The rules of the parts before and after the first `at`. Nothing if one is about whole words.
    pub fn split(at: char, before: Self, after: Self) -> Option<Self> {
        let mut cases = before.0.iter().chain(&after.0);
        if cases.any(|case| case.words().next().is_some()) {
            return None;
        }
        let split = Split { at, before, after };
        let case = Case {
            splits: vec![split],
            ..Case::any()
        };
        Some(case.into())
    }

    pub fn and(&self, other: &Self) -> Self {
        let pairs = self
            .0
            .iter()
            .flat_map(|a| other.0.iter().map(move |b| a.and(b)));
        Self(pairs.collect())
    }

    pub fn or(&self, other: &Self) -> Self {
        Self([&self.0[..], &other.0[..]].concat())
    }

    pub fn accepts(&self, text: &str) -> bool {
        self.0.iter().any(|case| case.accepts(text))
    }

    /// Whether every character of every text is ASCII. Then bytes and characters are the same.
    pub fn is_ascii(&self) -> bool {
        self.0.iter().all(|case| {
            // Without `^` and `$`, a pattern also has a set of all characters.
            let mut patterns = case.patterns.iter().filter(|(_, matches)| *matches);
            if patterns.any(|(pattern, _)| pattern.sets().all(Set::is_ascii)) {
                return true;
            }
            let is_listed = |words: &BTreeSet<String>| words.iter().all(|word| word.is_ascii());
            (case.first.is_ascii() && case.rest.is_ascii())
                || case.listed.as_ref().is_some_and(is_listed)
        })
    }
}

impl From<Case> for Rule {
    fn from(case: Case) -> Self {
        Self(vec![case])
    }
}

impl Case {
    fn any() -> Self {
        Self {
            min: 0,
            max: None,
            first: Set::all(),
            rest: Set::all(),
            last: Set::all(),
            beyond: Vec::new(),
            listed: None,
            except: BTreeSet::new(),
            patterns: Vec::new(),
            splits: Vec::new(),
        }
    }

    fn and(&self, other: &Self) -> Self {
        Self {
            min: self.min.max(other.min),
            max: self.max.into_iter().chain(other.max).min(),
            first: self.first.and(&other.first),
            rest: self.rest.and(&other.rest),
            last: self.last.and(&other.last),
            beyond: [&self.beyond[..], &other.beyond[..]].concat(),
            listed: match (&self.listed, &other.listed) {
                (Some(a), Some(b)) => Some(a.intersection(b).cloned().collect()),
                (a, b) => a.clone().or_else(|| b.clone()),
            },
            except: self.except.union(&other.except).cloned().collect(),
            patterns: [&self.patterns[..], &other.patterns[..]].concat(),
            splits: [&self.splits[..], &other.splits[..]].concat(),
        }
    }
}
