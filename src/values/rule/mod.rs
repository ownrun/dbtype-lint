//! The common form of a text rule. Both languages are read into it. `first_difference` compares two
//! rules exactly. `normal` only helps to describe a difference.

mod difference;
mod search;
mod set;
mod similar;
mod spelling;

use std::collections::BTreeSet;

use crate::values::amount::Amounts;
use crate::values::pattern::Pattern;

pub use difference::{differences, quoted};
pub use search::{TooLarge, beyond, first_difference};
use search::{alphabet, shortest};
pub use set::Set;
use similar::{has_other_letters, may_be_equal};

/// Which texts a type accepts: those that fit at least one case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule(Vec<Case>);

/// Whether the database can take `é` for `e` in the list. Rules with the same words are still equal.
#[derive(Debug, Clone, Copy, Default)]
struct Loose(bool);

impl PartialEq for Loose {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Loose {}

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
    /// A closed list of texts. The other fields count too.
    listed: Option<BTreeSet<String>>,
    is_loose: Loose,
    except: BTreeSet<String>,
    /// Patterns that say more than the fields above, and whether the text has to match them.
    patterns: Vec<(Pattern, bool)>,
    splits: Vec<Split>,
    /// The text has to fit each of these too.
    apart: Vec<Rule>,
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
        let cases = cases.map(|case| Case {
            min: 0,
            apart: case.apart.iter().map(Self::without_shortest).collect(),
            ..case
        });
        Self(cases.collect())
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

    /// A list of a database that can take `é` for `e`.
    pub fn loosely_listed(words: impl IntoIterator<Item = String>) -> Self {
        Case {
            listed: Some(words.into_iter().collect()),
            is_loose: Loose(true),
            ..Case::any()
        }
        .into()
    }

    pub fn is_list(&self) -> bool {
        self.0.iter().all(|case| case.listed.is_some())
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

    /// The rules of the parts before and after the first `at`. Nothing if one is about whole words,
    /// or the second part has a large limit.
    pub fn split(at: char, before: Self, after: Self) -> Option<Self> {
        // shortcut: the search keeps each length of the second part apart, which takes minutes for
        // large limits. Keep only the shortest and longest ones if a real rule needs more.
        const LARGEST: usize = 2048;
        let mut cases = before.0.iter().chain(&after.0);
        if after.largest() > LARGEST || cases.any(|case| !case.words().is_empty()) {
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
        /// Each further rule with an `OR` can double the cases, so more than these are kept apart.
        const MOST: usize = 64;
        let (own, others) = (self.0.len(), other.0.len());
        let mut cases = self.0.iter().chain(&other.0);
        // Copies of rules that are apart would double them again.
        let is_apart = own.max(others) > 1 && cases.any(|case| !case.apart.is_empty());
        if is_apart || (own.min(others) > 1 && own * others > MOST) {
            return self.alone().and(&other.alone()).into();
        }
        let pairs = self
            .0
            .iter()
            .flat_map(|a| other.0.iter().map(move |b| a.and(b)));
        Self::joined(pairs)
    }

    /// As one case.
    fn alone(&self) -> Case {
        match &self.0[..] {
            [case] => case.clone(),
            _ => Case {
                apart: vec![self.clone()],
                ..Case::any()
            },
        }
    }

    pub fn or(&self, other: &Self) -> Self {
        Self::one_of([self.clone(), other.clone()])
    }

    /// The texts that at least one of the rules accepts.
    pub fn one_of(rules: impl IntoIterator<Item = Self>) -> Self {
        Self::joined(rules.into_iter().flat_map(|rule| rule.0))
    }

    /// All lists as one, so that rules with many of them stay small.
    fn joined(all: impl Iterator<Item = Case>) -> Self {
        let (mut cases, mut words, mut place) = (Vec::new(), BTreeSet::new(), None);
        let any = Case::any();
        for mut case in all {
            match case.listed.take() {
                Some(listed) if case == any => {
                    place.get_or_insert(cases.len());
                    words.extend(listed);
                }
                listed => cases.push(Case { listed, ..case }),
            }
        }
        if let Some(place) = place
            && (!words.is_empty() || cases.is_empty())
        {
            let listed = Some(words);
            cases.insert(
                place,
                Case {
                    listed,
                    ..Case::any()
                },
            );
        }
        Self(cases)
    }

    /// No text has more characters. Nothing if there is no limit.
    pub fn longest(&self) -> Option<usize> {
        let cases = self.0.iter().map(Case::longest);
        cases.collect::<Option<Vec<_>>>()?.into_iter().max()
    }

    /// The shortest word of a list that has more characters.
    pub fn listed_beyond(&self, limit: usize) -> Option<&str> {
        let words = self.0.iter().flat_map(|case| {
            let words = case.listed.iter().flatten();
            words.filter(|word| case.accepts(word))
        });
        let words = words.map(|word| (word.chars().count(), word.as_str()));
        Some(words.filter(|(count, _)| *count > limit).min()?.1)
    }

    pub fn is_longer_than(&self, limit: usize) -> bool {
        self.0.iter().any(|case| case.is_longer_than(limit))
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
                || case.apart.iter().any(Self::is_ascii)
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
    /// Whether there is a text of more characters.
    fn is_longer_than(&self, limit: usize) -> bool {
        if self.longest().is_some_and(|longest| longest <= limit) {
            return false;
        }
        // `longest` looks at the words one by one.
        if self.listed.is_some() {
            return true;
        }
        let sets = [&self.first, &self.rest, &self.last];
        let is_free = sets.iter().all(|set| **set == Set::all())
            && self.beyond.is_empty()
            && self.splits.is_empty()
            && self.apart.is_empty();
        match &self.patterns[..] {
            [] if is_free => return self.max.is_none_or(|max| max >= self.min),
            [(pattern, true)] if is_free && self.max.is_none() => {
                return pattern.longest().is_none_or(|longest| longest >= self.min);
            }
            _ => {}
        }
        if self.has_long_text(limit) {
            return true;
        }
        // shortcut: the search takes seconds for large rules, so they are not compared, and neither
        // are those with rules kept apart. Look for the length alone, without the text, if one is
        // missed.
        let patterns = self.patterns.iter().map(|(one, _)| one.sets().count());
        let places: usize = patterns.sum();
        let is_large = limit > 10_000 || limit * places * places > 2_000_000;
        if is_large || !self.apart.is_empty() {
            return false;
        }
        let short = Rule::length(0, Some(limit));
        matches!(beyond(&self.clone().into(), &short), Ok(Some(_)))
    }

    /// Whether the shortest text of the rule still fits with one character that comes very often. This
    /// finds most long texts, and is much faster than the search for one.
    fn has_long_text(&self, limit: usize) -> bool {
        if limit > 1000 {
            return false;
        }
        let rule = Rule::from(self.clone());
        let Ok(Some((short, _))) = shortest(&rule, &Rule(Vec::new()), |a, _| a) else {
            return false;
        };
        let letters = alphabet(&[self]);
        let mut places = short.char_indices().map(|(at, _)| at).chain([short.len()]);
        places.any(|at| {
            let (before, after) = short.split_at(at);
            letters.iter().any(|c| {
                let many = c.to_string().repeat(limit + 1);
                self.accepts(&format!("{before}{many}{after}"))
            })
        })
    }

    fn longest(&self) -> Option<usize> {
        let listed = self.listed.as_ref().map(|words| {
            let words = words.iter().filter(|word| self.accepts(word));
            words.map(|word| word.chars().count()).max().unwrap_or(0)
        });
        let patterns = self.patterns.iter().filter(|(_, matches)| *matches);
        let splits = self.splits.iter().filter_map(|split| {
            let (before, after) = (split.before.longest()?, split.after.longest()?);
            Some(before + 1 + after)
        });
        let limits = self.max.into_iter().chain(listed).chain(splits);
        let limits = limits.chain(patterns.filter_map(|(pattern, _)| pattern.longest()));
        let limits = limits.chain(self.apart.iter().filter_map(Rule::longest));
        limits.min()
    }

    fn any() -> Self {
        Self {
            min: 0,
            max: None,
            first: Set::all(),
            rest: Set::all(),
            last: Set::all(),
            beyond: Vec::new(),
            listed: None,
            is_loose: Loose(false),
            except: BTreeSet::new(),
            patterns: Vec::new(),
            splits: Vec::new(),
            apart: Vec::new(),
        }
    }

    fn and(&self, other: &Self) -> Self {
        let mut both = Self {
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
            is_loose: Loose(self.is_loose.0 || other.is_loose.0),
            except: self.except.union(&other.except).cloned().collect(),
            patterns: [&self.patterns[..], &other.patterns[..]].concat(),
            splits: [&self.splits[..], &other.splits[..]].concat(),
            apart: [&self.apart[..], &other.apart[..]].concat(),
        };
        if let (Some(a), Some(b)) = (&self.listed, &other.listed) {
            let fold = |word: &String| match both.is_loose.0 {
                true => word.trim_end_matches(' ').to_lowercase(),
                false => word.to_lowercase(),
            };
            let others: BTreeSet<_> = b.iter().map(fold).collect();
            // Comparing each word with each other one takes long, and two plain ones are never equal.
            let odd: Vec<_> = others
                .iter()
                .filter(|word| has_other_letters(word))
                .collect();
            let may_be_other = |word: &String| {
                odd.iter().any(|other| may_be_equal(word, other))
                    || (has_other_letters(word)
                        && others.iter().any(|other| may_be_equal(word, other)))
            };
            let is_other = |word: &String| {
                let word = fold(word);
                others.contains(&word) || (both.is_loose.0 && may_be_other(&word))
            };
            // They have a word in common if the database ignores capitals or accents.
            if a.difference(b).any(is_other) {
                both.listed = Some(a.clone());
                both.apart.push(Rule::listed(b.iter().cloned()));
                return both;
            }
        }
        let Some(words) = &both.listed else {
            return both;
        };
        // Bytes and capitals can still change what fits, and `…` for `...`, so then the whole case
        // stays.
        let is_open = |word: &String| {
            word.contains(|c: char| !c.is_ascii() || c.is_alphabetic())
                || (both.is_loose.0 && word.contains("..."))
        };
        if words.iter().any(is_open) {
            return both;
        }
        let words = words.iter().filter(|word| both.accepts(word)).cloned();
        Self {
            listed: Some(words.collect()),
            ..Self::any()
        }
    }
}
