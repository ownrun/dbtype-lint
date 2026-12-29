//! The common form of a text rule. Both languages are read into it. `first_difference` compares two
//! rules exactly. `normal` only helps to describe a difference.

use std::collections::{BTreeMap, BTreeSet};

use crate::values::amount::Amounts;
use crate::values::pattern::Pattern;

/// A set of characters as sorted, separate ranges. Never holds U+0000, which PostgreSQL cannot
/// store, or surrogates, which are not characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set(Vec<(u32, u32)>);

impl Set {
    const LAST: u32 = 0x10_ffff;

    pub fn new(ranges: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut ranges: Vec<_> = ranges
            .into_iter()
            .flat_map(|(from, to)| {
                [
                    (from.max(1), to.min(0xd7ff)),
                    (from.max(0xe000), to.min(Self::LAST)),
                ]
            })
            .filter(|(from, to)| from <= to)
            .collect();
        ranges.sort_unstable();
        let merged = ranges
            .into_iter()
            .fold(Vec::new(), |mut merged, (from, to)| {
                match merged.last_mut() {
                    Some((_, end)) if from <= *end + 1 => *end = to.max(*end),
                    _ => merged.push((from, to)),
                }
                merged
            });
        Self(merged)
    }

    pub fn all() -> Self {
        Self::new([(1, Self::LAST)])
    }

    pub fn none() -> Self {
        Self(Vec::new())
    }

    pub fn of(accepts: impl Fn(char) -> bool) -> Self {
        Self::new(
            (1..=Self::LAST)
                .filter_map(char::from_u32)
                .filter(|c| accepts(*c))
                .map(|c| (u32::from(c), u32::from(c))),
        )
    }

    pub fn not(&self) -> Self {
        let starts = std::iter::once(1).chain(self.0.iter().map(|(_, to)| to + 1));
        let ends = self
            .0
            .iter()
            .map(|(from, _)| from - 1)
            .chain(std::iter::once(Self::LAST));
        Self::new(starts.zip(ends))
    }

    pub fn or(&self, other: &Self) -> Self {
        Self::new(self.0.iter().chain(&other.0).copied())
    }

    pub fn and(&self, other: &Self) -> Self {
        self.not().or(&other.not()).not()
    }

    pub fn minus(&self, other: &Self) -> Self {
        self.and(&other.not())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, c: char) -> bool {
        self.0
            .iter()
            .any(|(from, to)| (*from..=*to).contains(&u32::from(c)))
    }

    pub fn is_ascii(&self) -> bool {
        self.0.last().is_none_or(|(_, to)| *to < 0x80)
    }

    /// One character of the set, readable if possible.
    fn sample(&self) -> Option<char> {
        let readable = ('!'..='~').find(|c| self.has(*c));
        readable.or_else(|| self.0.first().and_then(|(from, _)| char::from_u32(*from)))
    }

    /// The set in words, such as `U+00A0, U+2000 to U+200A`.
    pub fn describe(&self) -> String {
        const SHOWN: usize = 6;
        let name = |code: u32| match char::from_u32(code) {
            Some(c) if c.is_ascii_graphic() => format!("`{c}`"),
            _ => format!("U+{code:04X}"),
        };
        // U+D800 to U+DFFF are not characters, so this is one range for a reader.
        let ranges = self.0.iter().fold(Vec::new(), |mut ranges, (from, to)| {
            match ranges.last_mut() {
                Some((_, end)) if (*end, *from) == (0xd7ff, 0xe000) => *end = *to,
                _ => ranges.push((*from, *to)),
            }
            ranges
        });
        let shown: Vec<_> = ranges
            .iter()
            .take(SHOWN)
            .map(|(from, to)| {
                if from == to {
                    name(*from)
                } else {
                    format!("{} to {}", name(*from), name(*to))
                }
            })
            .collect();
        let count: u32 = self.0.iter().map(|(from, to)| to - from + 1).sum();
        let more = if ranges.len() > SHOWN { ", ..." } else { "" };
        let plural = if count == 1 { "" } else { "s" };
        format!("{}{more} ({count} character{plural})", shown.join(", "))
    }
}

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

    fn start(&self) -> Vec<Option<Progress>> {
        self.0.iter().map(|case| Some(case.start())).collect()
    }

    /// Nothing if no case can accept a longer text.
    fn step(&self, all: &[Option<Progress>], at: usize, c: char) -> Option<Vec<Option<Progress>>> {
        let cases = self.0.iter().zip(all);
        let next: Vec<_> = cases
            .map(|(case, progress)| case.step(progress.as_ref()?, at, c))
            .collect();
        next.iter().any(Option::is_some).then_some(next)
    }

    fn ends(&self, all: &[Option<Progress>], count: usize) -> bool {
        let mut cases = self.0.iter().zip(all);
        cases.any(|(case, progress)| case.ends(progress.as_ref(), count, None))
    }

    /// The largest number in the rule. Behind it, a step does not depend on the position.
    fn largest(&self) -> usize {
        self.0.iter().map(Case::largest).max().unwrap_or(0)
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

    fn accepts(&self, text: &str) -> bool {
        let end = text
            .chars()
            .enumerate()
            .try_fold(self.start(), |progress, (position, c)| {
                self.step(&progress, position, c)
            });
        self.ends(end.as_ref(), text.chars().count(), Some(&text.to_owned()))
    }

    /// Drop most of what has no effect, so that a message names only what matters.
    fn normal(self) -> Normal {
        if let Some(words) = &self.listed {
            let words = words.iter().filter(|word| self.accepts(word)).cloned();
            return Normal::List(words.collect());
        }
        let shape = Self {
            except: BTreeSet::new(),
            ..self.clone()
        };
        let except = self
            .except
            .iter()
            .filter(|word| shape.accepts(word))
            .cloned()
            .collect();

        let at_most = |limit: usize| self.max.is_some_and(|max| max <= limit);
        let last = self.rest.and(&self.last);
        // A text of one character starts and ends with it. It must be outside every `beyond` set.
        let single = self
            .beyond
            .iter()
            .fold(self.first.and(&self.last), |single, set| single.minus(set));
        let rest = if at_most(2) {
            Set::none()
        } else {
            self.rest.clone()
        };
        let used = self.first.or(&rest).or(&last);
        // A longer text can stay inside a set only if it can start and end there.
        let sets: Vec<_> = self
            .beyond
            .iter()
            .filter(|set| !at_most(1) && !self.first.and(set).is_empty())
            .filter(|set| !last.and(set).is_empty())
            .map(|set| set.and(&used))
            .collect();
        let is_inside = |set: &Set, other: &Set| set != other && set.minus(other).is_empty();
        let mut beyond: Vec<_> = sets
            .iter()
            .filter(|set| !sets.iter().any(|other| is_inside(set, other)))
            .cloned()
            .collect();
        beyond.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        beyond.dedup();
        let min = self.min.max(usize::from(!self.beyond.is_empty()));
        let when = |used: bool, set: Set| if used { set } else { Set::none() };
        Normal::Shape(Shape {
            min,
            max: self.max,
            first: when(!at_most(1), self.first),
            rest: when(!at_most(1), rest),
            last: when(!at_most(1), last),
            single: when(min <= 1 && !at_most(0), single),
            beyond,
            except,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shape {
    min: usize,
    max: Option<usize>,
    first: Set,
    rest: Set,
    last: Set,
    /// The characters that are a complete text by themselves.
    single: Set,
    beyond: Vec<Set>,
    except: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Normal {
    List(BTreeSet<String>),
    Shape(Shape),
}

/// What one case still needs to know about the start of a text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Progress {
    ends_well: bool,
    /// Which of the `beyond` sets the text has left.
    left: Vec<bool>,
    /// Where the text can be in each pattern.
    places: Vec<BTreeSet<usize>>,
    parts: Vec<Part>,
}

/// Where the text is in a `Split`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Before(Vec<Option<Progress>>),
    /// With the length of the second part, up to the largest one that matters.
    After(Vec<Option<Progress>>, usize),
}

impl Split {
    fn step(&self, part: &Part, position: usize, c: char) -> Option<Part> {
        match part {
            Part::Before(all) if c == self.at => self
                .before
                .ends(all, position)
                .then(|| Part::After(self.after.start(), 0)),
            Part::Before(all) => self.before.step(all, position, c).map(Part::Before),
            Part::After(all, count) => {
                let next = self.after.step(all, *count, c)?;
                Some(Part::After(next, (count + 1).min(self.after.largest() + 1)))
            }
        }
    }

    fn ends(&self, part: &Part) -> bool {
        matches!(part, Part::After(all, count) if self.after.ends(all, *count))
    }
}

impl Case {
    fn start(&self) -> Progress {
        Progress {
            ends_well: true,
            left: vec![false; self.beyond.len()],
            places: vec![Pattern::start(); self.patterns.len()],
            parts: self
                .splits
                .iter()
                .map(|split| Part::Before(split.before.start()))
                .collect(),
        }
    }

    /// Add the character at `position`. Nothing is left if no longer text can be accepted.
    fn step(&self, progress: &Progress, position: usize, c: char) -> Option<Progress> {
        let allowed = if position == 0 {
            &self.first
        } else {
            &self.rest
        };
        if self.max.is_some_and(|max| position >= max) || !allowed.has(c) {
            return None;
        }
        let places: Vec<_> = self
            .patterns
            .iter()
            .zip(&progress.places)
            .map(|((pattern, _), places)| pattern.step(places, c))
            .collect();
        let is_lost = |((_, matches), places): (&(Pattern, bool), &BTreeSet<usize>)| {
            *matches && places.is_empty()
        };
        if self.patterns.iter().zip(&places).any(is_lost) {
            return None;
        }
        let parts = self.splits.iter().zip(&progress.parts);
        let parts = parts
            .map(|(split, part)| split.step(part, position, c))
            .collect::<Option<_>>()?;
        let left = self.beyond.iter().zip(&progress.left);
        Some(Progress {
            ends_well: self.last.has(c),
            left: left.map(|(set, left)| *left || !set.has(c)).collect(),
            places,
            parts,
        })
    }

    /// `word` is the text if it can still become one of the listed or forbidden words.
    fn ends(&self, progress: Option<&Progress>, count: usize, word: Option<&String>) -> bool {
        let is_in = |words: &BTreeSet<String>| word.is_some_and(|word| words.contains(word));
        progress.is_some_and(|progress| {
            let mut patterns = self.patterns.iter().zip(&progress.places);
            let mut splits = self.splits.iter().zip(&progress.parts);
            count >= self.min
                && progress.ends_well
                && progress.left.iter().all(|left| *left)
                && patterns.all(|((pattern, matches), places)| pattern.ends(places) == *matches)
                && splits.all(|(split, part)| split.ends(part))
                && self.listed.as_ref().is_none_or(is_in)
                && !is_in(&self.except)
        })
    }

    fn words(&self) -> impl Iterator<Item = &String> {
        self.listed.iter().flatten().chain(&self.except)
    }

    fn largest(&self) -> usize {
        let parts = self.splits.iter().flat_map(|s| [&s.before, &s.after]);
        let parts = parts.map(Rule::largest).max().unwrap_or(0);
        self.min.max(self.max.unwrap_or(0)).max(parts)
    }

    fn sets(&self) -> Vec<Set> {
        let patterns = self.patterns.iter().flat_map(|(pattern, _)| pattern.sets());
        let parts = self.splits.iter().flat_map(|split| {
            let at = u32::from(split.at);
            let cases = split.before.0.iter().chain(&split.after.0);
            cases.flat_map(Self::sets).chain([Set::new([(at, at)])])
        });
        [&self.first, &self.rest, &self.last]
            .into_iter()
            .chain(&self.beyond)
            .chain(patterns)
            .cloned()
            .chain(parts)
            .collect()
    }
}

/// The progress in each case of the first rule and then of the second.
type Position = (Vec<Option<Progress>>, Option<String>);

/// The shortest text for which `wanted` holds, given whether each of the rules accepts it.
/// Nothing if there is no such text.
///
/// Reads both rules side by side, one character at a time, and keeps each different state once.
/// Characters that no set tells apart lead to the same state, so one of them stands for all.
fn shortest(a: &Rule, b: &Rule, wanted: impl Fn(bool, bool) -> bool) -> Option<String> {
    // Without this, a limit of a million characters takes minutes.
    if a == b {
        return None;
    }
    let cases: Vec<&Case> = a.0.iter().chain(&b.0).collect();
    let words: BTreeSet<&String> = cases.iter().flat_map(|case| case.words()).collect();
    let letters = words
        .iter()
        .flat_map(|word| word.chars())
        .map(|c| Set::new([(u32::from(c), u32::from(c))]));
    let sets = cases.iter().flat_map(|case| case.sets());
    let alphabet: Vec<char> = sets
        .chain(letters)
        .fold(vec![Set::all()], |classes: Vec<Set>, set| {
            classes
                .iter()
                .flat_map(|class| [class.and(&set), class.minus(&set)])
                .filter(|class| !class.is_empty())
                .collect()
        })
        .iter()
        .filter_map(Set::sample)
        .collect();

    // Behind the largest number in the rules, a step no longer depends on the position. A state
    // that was there before leads to nothing new, and there are only so many states.
    let largest = cases
        .iter()
        .map(|case| case.largest())
        .chain(words.iter().map(|word| word.chars().count()))
        .max()
        .unwrap_or(0);
    let start = cases.iter().map(|case| Some(case.start())).collect();
    let mut states: BTreeMap<Position, String> =
        BTreeMap::from([((start, Some(String::new())), String::new())]);
    let mut seen: BTreeSet<Position> = BTreeSet::new();
    let mut count = 0;
    while !states.is_empty() {
        let found = states.iter().find(|((progress, word), _)| {
            let answers: Vec<bool> = cases
                .iter()
                .zip(progress)
                .map(|(case, progress)| case.ends(progress.as_ref(), count, word.as_ref()))
                .collect();
            let (in_a, in_b) = answers.split_at(a.0.len());
            wanted(in_a.contains(&true), in_b.contains(&true))
        });
        if let Some((_, text)) = found {
            return Some(text.clone());
        }
        let mut next = BTreeMap::new();
        states.iter().for_each(|((progress, word), text)| {
            alphabet.iter().for_each(|c| {
                let progress: Vec<_> = cases
                    .iter()
                    .zip(progress)
                    .map(|(case, progress)| case.step(progress.as_ref()?, count, *c))
                    .collect();
                if progress.iter().all(Option::is_none) {
                    return;
                }
                let word = word
                    .as_ref()
                    .map(|word| format!("{word}{c}"))
                    .filter(|start| words.iter().any(|word| word.starts_with(start)));
                next.entry((progress, word))
                    .or_insert_with(|| format!("{text}{c}"));
            });
        });
        count += 1;
        if count > largest {
            next.retain(|position, _| seen.insert(position.clone()));
        }
        states = next;
    }
    None
}

/// The shortest text that only one of the rules accepts. Nothing if the rules are equal.
pub fn first_difference(a: &Rule, b: &Rule) -> Option<String> {
    shortest(a, b, |a, b| a != b)
}

/// The shortest text that the first rule accepts and the second does not.
pub fn beyond(a: &Rule, b: &Rule) -> Option<String> {
    if *b == Rule::any() {
        return None;
    }
    shortest(a, b, |a, b| a && !b)
}

/// A text for a message.
pub fn quoted(text: &str) -> String {
    const SHOWN: usize = 40;
    let count = text.chars().count();
    if count > SHOWN {
        format!("a text of {count} characters")
    } else {
        format!("{text:?}")
    }
}

/// What differs between two rules, in words. Empty if they accept the same texts.
pub fn differences(sql: &Rule, rust: &Rule, code: &str) -> Vec<String> {
    let examples: Vec<_> = [("SQL", beyond(sql, rust)), (code, beyond(rust, sql))]
        .into_iter()
        .filter_map(|(side, text)| Some(format!("example: only {side} accepts {}", quoted(&text?))))
        .collect();
    if examples.is_empty() {
        return Vec::new();
    }
    if first_difference(sql, &Rule::any()).is_none() {
        return vec!["SQL allows every text".to_owned()];
    }
    let mut found = match (&sql.0[..], &rust.0[..]) {
        ([sql], [rust]) if sql.patterns.is_empty() && rust.patterns.is_empty() => {
            describe(&sql.clone().normal(), &rust.clone().normal(), code)
        }
        // The examples say more than a description of several cases or of a pattern.
        _ => Vec::new(),
    };
    found.extend(examples);
    found
}

fn describe(sql: &Normal, rust: &Normal, code: &str) -> Vec<String> {
    let (sql, rust) = match (sql, rust) {
        (Normal::Shape(sql), Normal::Shape(rust)) => (sql, rust),
        (Normal::List(sql), Normal::List(rust)) => {
            return words("value", "has", sql, rust, code);
        }
        (Normal::List(sql), Normal::Shape(_)) => {
            return vec![format!(
                "SQL has a closed list ({}), {code} does not",
                join(sql)
            )];
        }
        (Normal::Shape(_), Normal::List(rust)) => {
            return vec![format!(
                "{code} has a closed list ({}), SQL does not",
                join(rust)
            )];
        }
    };
    let mut found = Vec::new();
    if sql.min != rust.min {
        let least = |min: usize| match min {
            0 => "allows an empty text".to_owned(),
            min => format!("needs at least {min}"),
        };
        found.push(format!(
            "shortest text: SQL {}, {code} {}",
            least(sql.min),
            least(rust.min)
        ));
    }
    if sql.max != rust.max {
        let most = |max: Option<usize>| {
            max.map_or_else(|| "has no limit".to_owned(), |max| format!("allows {max}"))
        };
        found.push(format!(
            "longest text: SQL {}, {code} {}",
            most(sql.max),
            most(rust.max)
        ));
    }
    let (more_sql, more_rust) = (sql.rest.minus(&rust.rest), rust.rest.minus(&sql.rest));
    let place = |name: &str, a: &Set, b: &Set, known: (&Set, &Set)| {
        sides(
            name,
            &a.minus(b).minus(known.0),
            &b.minus(a).minus(known.1),
            code,
        )
    };
    let none = Set::none();
    let known = (&more_sql, &more_rust);
    found.extend(place("characters", &sql.rest, &rust.rest, (&none, &none)));
    found.extend(place("first character", &sql.first, &rust.first, known));
    found.extend(place("last character", &sql.last, &rust.last, known));
    if found.is_empty() {
        let known = (&none, &none);
        found.extend(place("single character", &sql.single, &rust.single, known));
    }
    found.extend(blank("SQL", sql, rust));
    found.extend(blank(code, rust, sql));
    found.extend(words("word", "forbids", &sql.except, &rust.except, code));
    found
}

/// Say it when only `side` accepts texts made of nothing but spaces, for example.
fn blank(side: &str, shape: &Shape, other: &Shape) -> Vec<String> {
    other
        .beyond
        .iter()
        .filter(|set| !shape.beyond.contains(set))
        .filter(|set| {
            let longer = !shape.first.and(set).is_empty() && !shape.last.and(set).is_empty();
            longer || !shape.single.and(set).is_empty()
        })
        .map(|set| {
            format!(
                "whole text: only {side} allows nothing but {}",
                set.describe()
            )
        })
        .collect()
}

fn sides(name: &str, only_sql: &Set, only_rust: &Set, code: &str) -> Vec<String> {
    [("SQL", only_sql), (code, only_rust)]
        .into_iter()
        .filter(|(_, set)| !set.is_empty())
        .map(|(side, set)| format!("{name}: only {side} allows {}", set.describe()))
        .collect()
}

fn words(
    name: &str,
    verb: &str,
    sql: &BTreeSet<String>,
    rust: &BTreeSet<String>,
    code: &str,
) -> Vec<String> {
    [("SQL", sql, rust), (code, rust, sql)]
        .into_iter()
        .map(|(side, a, b)| (side, a.difference(b).cloned().collect::<BTreeSet<_>>()))
        .filter(|(_, only)| !only.is_empty())
        .map(|(side, only)| format!("{name}: only {side} {verb} {}", join(&only)))
        .collect()
}

fn join(words: &BTreeSet<String>) -> String {
    let words: Vec<_> = words.iter().map(|word| format!("`{word}`")).collect();
    words.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text of up to four characters over a small alphabet.
    fn texts() -> Vec<String> {
        let grow = |texts: &Vec<String>| {
            texts
                .iter()
                .flat_map(|text| ["a", "b", " "].map(|c| format!("{text}{c}")))
                .collect::<Vec<_>>()
        };
        let first = vec![String::new()];
        std::iter::successors(Some(first), |texts| Some(grow(texts)))
            .take(5)
            .flatten()
            .collect()
    }

    fn pattern(text: &str, matches: bool) -> Rule {
        let hir = regex_syntax::parse(text).ok();
        let pattern = hir.and_then(|hir| Pattern::new(&hir));
        pattern.map_or_else(Rule::any, |pattern| Rule::pattern(pattern, matches))
    }

    /// Compare many pairs of small rules with the answers for every text they can accept.
    #[test]
    fn rules_are_equal_exactly_when_all_answers_are() {
        let set = |chars: &'static str| Set::of(|c| chars.contains(c));
        let sets = ["ab ", "ab", "a", "a "].map(set);
        let alphabet = Rule::every(set("ab ")).and(&Rule::length(0, Some(4)));
        let edges: Vec<Rule> = sets
            .iter()
            .flat_map(|first| sets.iter().map(move |last| (first, last)))
            .flat_map(|(first, last)| {
                sets.iter().map(|rest| {
                    Rule::first(first.clone())
                        .and(&Rule::last(last.clone()))
                        .and(&Rule::rest(rest.clone()))
                })
            })
            .collect();
        let extras = [
            Rule::any(),
            Rule::length(1, None),
            Rule::length(0, Some(3)),
            Rule::length(3, Some(3)),
            Rule::beyond(set(" ")),
            Rule::beyond(set("a")),
            Rule::beyond(set("a ")),
            Rule::beyond(set("a")).and(&Rule::beyond(set(" "))),
            Rule::length(0, Some(2)),
            Rule::length(2, Some(2)).and(&Rule::beyond(set(" "))),
            Rule::except(["ab".to_owned()]),
            Rule::listed(["a".to_owned(), "b ".to_owned()]),
            pattern("^a+ ?b", true),
            pattern("ab|b $", false),
            Rule::length(0, Some(0)).or(&Rule::beyond(set("b "))),
            Rule::listed(["ab ".to_owned()]).or(&pattern("^(a|bb)*$", true)),
        ];
        let texts = texts();
        let rules: Vec<(Vec<bool>, Rule)> = edges
            .iter()
            .flat_map(|edge| extras.iter().map(|extra| edge.and(extra)))
            .map(|rule| rule.and(&alphabet))
            .map(|rule| {
                let answers = texts.iter().map(|text| rule.accepts(text)).collect();
                (answers, rule)
            })
            .collect();
        // Comparing with every tenth rule keeps this test short and still mixes all kinds.
        let compare = |(a_answers, a): &(Vec<bool>, Rule)| {
            rules
                .iter()
                .skip(a_answers.iter().filter(|yes| **yes).count() % 10)
                .step_by(10)
                .for_each(|(b_answers, b)| match first_difference(a, b) {
                    None => assert_eq!(a_answers, b_answers, "{a:?}\n{b:?}"),
                    Some(text) => {
                        assert_ne!(a.accepts(&text), b.accepts(&text), "{text:?}\n{a:?}\n{b:?}");
                    }
                });
        };
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        std::thread::scope(|scope| {
            rules
                .chunks(rules.len().div_ceil(threads))
                .for_each(|part| {
                    scope.spawn(move || part.iter().for_each(compare));
                });
        });
    }

    /// Without a limit, the search must still end and find late differences.
    #[test]
    fn long_and_open_ended_rules_are_compared() {
        let set = |chars: &'static str| Set::of(|c| chars.contains(c));
        let open = Rule::every(set("ab"));
        assert_eq!(first_difference(&open, &open.clone()), None);
        let limited = open.and(&Rule::length(0, Some(4096)));
        let text = first_difference(&open, &limited).unwrap_or_default();
        assert_eq!(text.chars().count(), 4097);
        let twice = open
            .and(&Rule::beyond(set("a")))
            .and(&Rule::beyond(set("b")));
        let once = open.and(&Rule::beyond(set("a")));
        let text = first_difference(&twice, &once).unwrap_or_default();
        assert_ne!(twice.accepts(&text), once.accepts(&text));
        // A list and a pattern can be the same rule.
        let list = Rule::listed(["a".to_owned(), "b".to_owned()]);
        let pattern = Rule::every(set("ab")).and(&Rule::length(1, Some(1)));
        assert_eq!(first_difference(&list, &pattern), None);
    }

    #[test]
    fn sets_are_exact() {
        let digits = Set::of(|c| c.is_ascii_digit());
        assert_eq!(digits, Set::new([(0x35, 0x39), (0x30, 0x34)]));
        assert_eq!(digits.not().not(), digits);
        assert_eq!(digits.or(&digits.not()), Set::all());
        assert!(digits.and(&digits.not()).is_empty());
        assert_eq!(digits.describe(), "`0` to `9` (10 characters)");
    }
}
