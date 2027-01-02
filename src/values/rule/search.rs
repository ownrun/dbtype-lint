//! Search for the shortest text that only one of two rules accepts.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use crate::values::pattern::Pattern;
use crate::values::rule::difference::{SHOWN, quoted};
use crate::values::rule::{Case, Rule, Set, Split};

/// What one case still needs to know about the start of a text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Progress {
    ends_well: bool,
    /// Which of the `beyond` sets the text has left.
    left: Vec<bool>,
    /// Where the text can be in each pattern.
    places: Vec<BTreeSet<usize>>,
    parts: Vec<Part>,
    /// In each rule that is kept apart.
    apart: Vec<Vec<Option<Progress>>>,
}

/// Where the text is in a `Split`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Before(Vec<Option<Progress>>),
    /// With the length of the second part, up to the largest one that matters.
    After(Vec<Option<Progress>>, usize),
}

/// About how much memory this takes.
fn bytes(all: &[Option<Progress>]) -> usize {
    let inner = all.iter().flatten().map(|progress| {
        // Even a small set takes a whole node.
        let places = progress.places.iter();
        let places = places.map(|set| 24 + 112 * set.len().div_ceil(6));
        let parts = progress.parts.iter().map(|part| match part {
            Part::Before(all) | Part::After(all, _) => size_of::<Part>() + bytes(all),
        });
        let apart = progress.apart.iter().map(|all| 24 + bytes(all));
        progress.left.len() + places.chain(parts).chain(apart).sum::<usize>()
    });
    size_of_val(all) + inner.sum::<usize>()
}

impl Rule {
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

    fn ends(&self, all: &[Option<Progress>], count: usize, word: Option<&String>) -> bool {
        let mut cases = self.0.iter().zip(all);
        cases.any(|(case, progress)| case.ends(progress.as_ref(), count, word))
    }

    /// The largest number in the rule.
    pub(super) fn largest(&self) -> usize {
        self.0.iter().flat_map(Case::limits).max().unwrap_or(0)
    }
}

impl Split {
    fn step(&self, part: &Part, position: usize, c: char) -> Option<Part> {
        match part {
            Part::Before(all) if c == self.at => self
                .before
                .ends(all, position, None)
                .then(|| Part::After(self.after.start(), 0)),
            Part::Before(all) => self.before.step(all, position, c).map(Part::Before),
            Part::After(all, count) => {
                let next = self.after.step(all, *count, c)?;
                Some(Part::After(next, (count + 1).min(self.after.largest() + 1)))
            }
        }
    }

    fn ends(&self, part: &Part) -> bool {
        matches!(part, Part::After(all, count) if self.after.ends(all, *count, None))
    }
}

impl Case {
    pub(super) fn accepts(&self, text: &str) -> bool {
        let end = text
            .chars()
            .enumerate()
            .try_fold(self.start(), |progress, (position, c)| {
                self.step(&progress, position, c)
            });
        self.ends(end.as_ref(), text.chars().count(), Some(&text.to_owned()))
    }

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
            apart: self.apart.iter().map(Rule::start).collect(),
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
        let is_lost = |((pattern, matches), places): (&(Pattern, bool), &BTreeSet<usize>)| {
            if *matches {
                places.is_empty()
            } else {
                pattern.is_done(places)
            }
        };
        if self.patterns.iter().zip(&places).any(is_lost) {
            return None;
        }
        let parts = self.splits.iter().zip(&progress.parts);
        let parts = parts
            .map(|(split, part)| split.step(part, position, c))
            .collect::<Option<_>>()?;
        let apart = self.apart.iter().zip(&progress.apart);
        let apart = apart
            .map(|(rule, all)| rule.step(all, position, c))
            .collect::<Option<_>>()?;
        let left = self.beyond.iter().zip(&progress.left);
        Some(Progress {
            ends_well: self.last.has(c),
            left: left.map(|(set, left)| *left || !set.has(c)).collect(),
            places,
            parts,
            apart,
        })
    }

    /// `word` is the text if it can still become one of the listed or forbidden words.
    fn ends(&self, progress: Option<&Progress>, count: usize, word: Option<&String>) -> bool {
        let is_in = |words: &BTreeSet<String>| word.is_some_and(|word| words.contains(word));
        progress.is_some_and(|progress| {
            let mut patterns = self.patterns.iter().zip(&progress.places);
            let mut splits = self.splits.iter().zip(&progress.parts);
            let mut apart = self.apart.iter().zip(&progress.apart);
            count >= self.min
                && progress.ends_well
                && progress.left.iter().all(|left| *left)
                && patterns.all(|((pattern, matches), places)| pattern.ends(places) == *matches)
                && splits.all(|(split, part)| split.ends(part))
                && self.listed.as_ref().is_none_or(is_in)
                && !is_in(&self.except)
                && apart.all(|(rule, all)| rule.ends(all, count, word))
        })
    }

    pub(super) fn words(&self) -> Vec<&String> {
        let apart = self.apart.iter().flat_map(|rule| &rule.0);
        let own = self.listed.iter().flatten().chain(&self.except);
        own.chain(apart.flat_map(Self::words)).collect()
    }

    /// The numbers in the rule. Only at them, a step or an end depends on the position.
    fn limits(&self) -> Vec<usize> {
        let parts = self.splits.iter().flat_map(|s| [&s.before, &s.after]);
        let parts = parts.chain(&self.apart);
        let parts = parts.flat_map(|rule| rule.0.iter().flat_map(Self::limits));
        [self.min]
            .into_iter()
            .chain(self.max)
            .chain(parts)
            .collect()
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
            .chain(
                self.apart
                    .iter()
                    .flat_map(|rule| &rule.0)
                    .flat_map(Self::sets),
            )
            .collect()
    }
}

/// One character for each group that the rules do not tell apart.
pub(super) fn alphabet(cases: &[&Case]) -> Vec<char> {
    let words = cases.iter().flat_map(|case| case.words());
    let letters: BTreeSet<char> = words.flat_map(|word| word.chars()).collect();
    let letters = letters.into_iter().map(u32::from);
    let letters = letters.map(|c| Set::new([(c, c)]));
    let sets = cases.iter().flat_map(|case| case.sets()).chain(letters);
    let all = sets.fold(vec![Set::all()], |classes: Vec<Set>, set| {
        classes
            .iter()
            .flat_map(|class| [class.and(&set), class.minus(&set)])
            .filter(|class| !class.is_empty())
            .collect()
    });
    all.iter().filter_map(Set::sample).collect()
}

/// How many bytes the search may remember.
const MOST: usize = 400_000_000;

/// The search would need too much memory, so nothing can be said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge;

/// The progress in each case of the first rule and then of the second.
type Position = (Vec<Option<Progress>>, Option<String>);

/// The shortest text for which `wanted` holds, given whether each of the rules accepts it, and its
/// length. Nothing if there is no such text. Of a text that is too long to show, parts can be left
/// out.
///
/// Reads both rules side by side, one character at a time, and keeps each different state once.
/// Characters that no set tells apart lead to the same state, so one of them stands for all.
/// Rules that each look for another character anywhere in the text double the states, as each set of
/// characters found so far is one. So it gives up at some size.
pub(super) fn shortest(
    a: &Rule,
    b: &Rule,
    wanted: impl Fn(bool, bool) -> bool,
) -> Result<Option<(String, usize)>, TooLarge> {
    shortest_within(a, b, wanted, MOST)
}

fn shortest_within(
    a: &Rule,
    b: &Rule,
    wanted: impl Fn(bool, bool) -> bool,
    most: usize,
) -> Result<Option<(String, usize)>, TooLarge> {
    if a == b {
        return Ok(None);
    }
    let cases: Vec<&Case> = a.0.iter().chain(&b.0).collect();
    let words: BTreeSet<&String> = cases.iter().flat_map(|case| case.words()).collect();
    let alphabet = alphabet(&cases);

    // Behind the largest number in the rules, a step no longer depends on the position. A state
    // that was there before leads to nothing new, and there are only so many states.
    let limits: BTreeSet<usize> = cases.iter().flat_map(|case| case.limits()).collect();
    let lengths = words.iter().map(|word| word.chars().count());
    let largest = limits.iter().copied().chain(lengths).max().unwrap_or(0);
    let start = cases.iter().map(|case| Some(case.start())).collect();
    // The last character of each text, and where the text before it is. A copy of the whole text in
    // each state takes minutes for a million characters.
    let mut texts: Vec<(usize, char)> = Vec::new();
    let mut states: BTreeMap<Position, Option<usize>> =
        BTreeMap::from([((start, Some(String::new())), None)]);
    let mut seen: BTreeSet<Position> = BTreeSet::new();
    let mut count = 0_usize;
    let (mut size, mut seen_size) = (0, 0);
    // The states at an earlier length, the first limit behind it, and for how long to keep them.
    let mut earlier: (usize, Option<usize>, usize, Vec<Position>) = (0, None, 0, Vec::new());
    while !states.is_empty() {
        // Between two limits, the same states lead to the same states again. So go on right before
        // the next limit, as walking through billions of lengths has no end.
        let limit = limits.range(count.saturating_add(1)..).next().copied();
        if let Some(next) = limit.filter(|_| count > SHOWN) {
            let (at, before, kept, known) = &earlier;
            if *before == limit && states.keys().eq(known) {
                let round = count - at;
                count += (next - count) / round * round;
            } else if *before != limit || count - at >= *kept {
                // Some states never come back, so later ones have to take their place.
                let kept = if *before == limit { kept * 2 } else { 1 };
                earlier = (count, limit, kept, states.keys().cloned().collect());
            }
        }
        let found = states.iter().find(|((progress, word), _)| {
            let answers: Vec<bool> = cases
                .iter()
                .zip(progress)
                .map(|(case, progress)| case.ends(progress.as_ref(), count, word.as_ref()))
                .collect();
            let (in_a, in_b) = answers.split_at(a.0.len());
            wanted(in_a.contains(&true), in_b.contains(&true))
        });
        if let Some((_, last)) = found {
            let before = |(at, _): &(usize, char)| texts.get(*at);
            let all = std::iter::successors(last.and_then(|at| texts.get(at)), |one| before(one));
            let text: Vec<_> = all.map(|(_, c)| *c).collect();
            return Ok(Some((text.into_iter().rev().collect(), count)));
        }
        let mut next = BTreeMap::new();
        let mut next_size = 0;
        for ((progress, word), last) in &states {
            if size + next_size + seen_size > most {
                return Err(TooLarge);
            }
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
                    .filter(|start| {
                        let next = words.range::<&String, _>(start..).next();
                        next.is_some_and(|word| word.starts_with(start))
                    });
                if let Entry::Vacant(entry) = next.entry((progress, word)) {
                    let (progress, word) = entry.key();
                    next_size += 100 + bytes(progress) + word.as_ref().map_or(0, String::len);
                    // Nothing is at the largest place, so the first character has none before it.
                    texts.push((last.unwrap_or(usize::MAX), *c));
                    entry.insert(Some(texts.len() - 1));
                }
            });
        }
        let Some(longer) = count.checked_add(1) else {
            return Ok(None);
        };
        count = longer;
        if count > largest {
            next.retain(|position, _| seen.insert(position.clone()));
            seen_size += next_size;
        }
        states = next;
        size = next_size;
    }
    Ok(None)
}

/// The shortest text that only one of the rules accepts, and its length. Nothing if the rules are
/// equal.
pub fn first_difference(a: &Rule, b: &Rule) -> Result<Option<(String, usize)>, TooLarge> {
    shortest(a, b, |a, b| a != b)
}

/// The shortest text that the first rule accepts and the second does not, in words.
pub fn beyond(a: &Rule, b: &Rule) -> Result<Option<String>, TooLarge> {
    if *b == Rule::any() {
        return Ok(None);
    }
    let found = shortest(a, b, |a, b| a && !b)?;
    Ok(found.map(|(text, count)| quoted(&text, count)))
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

    /// Each character that is not allowed doubled the states, although a text with one is lost.
    #[test]
    fn many_characters_can_be_forbidden() {
        let all = [
            "/", ":", "<", ">", "#", "&", "%", "!", "a", "b", "c", "d", "e", "f",
        ];
        let none = |all: &[&str]| {
            let rules = all.iter().map(|c| pattern(c, false));
            rules.fold(Rule::length(0, Some(99)), |rule, one| rule.and(&one))
        };
        let one_more = shortest_within(&none(&all[1..]), &none(&all), |a, b| a != b, 1_000_000);
        assert_eq!(one_more, Ok(Some(("/".to_owned(), 1))));
        let more = none(&all).and(&Rule::length(0, Some(98)));
        let longer = shortest_within(&none(&all), &more, |a, b| a != b, 1_000_000);
        assert!(longer.is_ok_and(|found| found.is_some_and(|(_, count)| count == 99)));
    }

    fn pattern(text: &str, matches: bool) -> Rule {
        let hir = regex_syntax::parse(text).ok();
        let pattern = hir.and_then(|hir| Pattern::new(&hir));
        pattern.map_or_else(Rule::any, |pattern| Rule::pattern(pattern, matches))
    }

    #[test]
    fn the_longest_text_is_known() {
        let listed = |words: &[&str]| Rule::listed(words.iter().map(|word| (*word).to_owned()));
        let short = regex_syntax::parse("^[a-z]{1,4}$").ok();
        let short = short.and_then(|hir| Pattern::new(&hir));
        let split = || Rule::split('@', Rule::length(1, Some(5)), Rule::length(1, Some(6)));
        let cases = [
            (Rule::any(), None),
            (Rule::length(1, Some(30)), Some(30)),
            (listed(&["new", "gone"]), Some(4)),
            (
                listed(&["new", "gone"]).and(&Rule::except(["gone".to_owned()])),
                Some(3),
            ),
            (listed(&["new"]).or(&Rule::length(0, Some(9))), Some(9)),
            (listed(&["new"]).or(&Rule::length(5, None)), None),
            // This refuses the short texts.
            (
                short.map_or_else(Rule::any, |one| Rule::pattern(one, false)),
                None,
            ),
            (split().unwrap_or_else(Rule::any), Some(12)),
        ];
        for (rule, longest) in cases {
            assert_eq!(rule.longest(), longest, "{rule:?}");
            for limit in [2, 3, 4, 9, 12, 30] {
                let expected = longest.is_none_or(|longest| longest > limit);
                assert_eq!(rule.is_longer_than(limit), expected, "{limit} {rule:?}");
            }
        }
    }

    /// Each set of letters found so far is a state.
    #[test]
    fn the_search_stops_at_a_size() {
        let find = |c| pattern(&format!("{c}"), true);
        let all = ('a'..='h').fold(Rule::any(), |all, c| all.and(&find(c)));
        let search = |most| shortest_within(&all, &Rule(Vec::new()), |a, _| a, most);
        assert_eq!(search(10_000), Err(TooLarge));
        let found = search(MOST).ok().flatten();
        assert_eq!(found.map(|(_, count)| count), Some(8));
    }

    /// The length is also known if there are too many rules to join them.
    #[test]
    fn many_rules_can_need_a_long_text() {
        let word = |at: u32| char::from_u32(u32::from('a') + at).unwrap_or('a');
        let start = |at| pattern(&format!("^{}", word(at)), false);
        let open = (0..12).fold(Rule::any(), |all, at| {
            all.and(&start(at).or(&pattern("z$", true)))
        });
        assert!(open.0.iter().any(|case| !case.apart.is_empty()));
        assert!(open.is_longer_than(5));
        assert!(!open.and(&Rule::length(0, Some(5))).is_longer_than(5));
        assert!(open.and(&Rule::length(0, Some(6))).is_longer_than(5));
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
                    Err(TooLarge) => assert_eq!(Some(a), None, "{b:?}"),
                    Ok(None) => assert_eq!(a_answers, b_answers, "{a:?}\n{b:?}"),
                    Ok(Some((text, _))) => {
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

    /// Rules that are kept apart give the same answers as each of them alone.
    #[test]
    fn many_joined_rules_are_exact() {
        let word = |text: &str| Rule::listed([text.to_owned()]);
        let parts = [
            pattern("^a", true).or(&pattern("b$", true)),
            pattern("aa", false).or(&Rule::length(4, None)),
            word("a").or(&Rule::length(2, None)),
            pattern("^ ", false).or(&word(" b")),
            pattern(" $", false).or(&pattern("^b", true)),
            Rule::length(0, Some(3)).or(&pattern("b b", true)),
            pattern("bbb", false).or(&Rule::except(["abbb".to_owned()])),
            pattern("^ab", false).or(&pattern("a$", true)),
        ];
        let join = |parts: &[Rule]| parts.iter().fold(Rule::any(), |all, one| all.and(one));
        let all = join(&parts);
        assert!(all.0.iter().any(|case| !case.apart.is_empty()));
        for text in texts() {
            let expected = parts.iter().all(|one| one.accepts(&text));
            assert_eq!(all.accepts(&text), expected, "{text:?}");
        }
        let turned: Vec<_> = parts.iter().rev().cloned().collect();
        assert_eq!(first_difference(&all, &join(&turned)), Ok(None));
        for left_out in 0..parts.len() {
            let mut fewer = parts.to_vec();
            let gone = fewer.remove(left_out);
            let example = shortest(&join(&fewer), &all, |a, b| a && !b);
            // Only the text says which of them it is about.
            if let Ok(Some((text, _))) = example {
                assert!(!gone.accepts(&text), "{text:?}");
                assert!(fewer.iter().all(|one| one.accepts(&text)), "{text:?}");
            } else {
                let is_same = |text: &String| all.accepts(text) == join(&fewer).accepts(text);
                assert!(texts().iter().all(is_same), "{left_out}");
            }
        }
    }

    #[test]
    fn repetitions_with_a_limit_are_exact() {
        for (short, written) in [
            ("^a{1,3}b$", "^(ab|aab|aaab)$"),
            ("^b(aa|b){0,2}$", "^b(|aa|b|aaaa|aab|baa|bb)$"),
            ("^(a?b?){0,2}$", "^(a|b|ab|)(a|b|ab|)$"),
            ("^(a{1,2}b){2,3}$", "^aa?baa?b(aa?b)?$"),
        ] {
            let (short, written) = (pattern(short, true), pattern(written, true));
            assert_ne!(short, Rule::any());
            assert_eq!(first_difference(&short, &written), Ok(None));
        }
    }

    /// Without a limit, the search must still end and find late differences.
    #[test]
    fn long_and_open_ended_rules_are_compared() {
        let set = |chars: &'static str| Set::of(|c| chars.contains(c));
        let open = Rule::every(set("ab"));
        assert_eq!(first_difference(&open, &open.clone()), Ok(None));
        let limited = open.and(&Rule::length(0, Some(4096)));
        let count = |a: &Rule, b: &Rule| {
            first_difference(a, b)
                .ok()
                .flatten()
                .map(|(_, count)| count)
        };
        assert_eq!(count(&open, &limited), Some(4097));
        // These took minutes, or had no end.
        let most = usize::MAX;
        for long in [200_000, 4_294_967_295, most - 1] {
            let limited = Rule::length(0, Some(long));
            assert_eq!(count(&Rule::any(), &limited), Some(long + 1));
            let (even, third) = (pattern("^(aa)*$", true), pattern("^(aaa)*$", true));
            let (even, third) = (even.and(&limited), third.and(&limited));
            let long = Rule::length(long - 100, None);
            let both = pattern("^(a{6})*$", true).and(&limited).and(&long);
            assert_eq!(
                first_difference(&even.and(&third).and(&long), &both),
                Ok(None)
            );
        }
        // Behind the first limit, the states of the shorter rule are still there for a moment.
        let hex = pattern("^([0-9a-f]{2})*$", true).and(&Rule::length(0, Some(1_000_000_000)));
        let all = pattern("^([0-9a-f]{2})*$", true).and(&Rule::length(0, Some(4_294_967_295)));
        assert_eq!(count(&hex, &all), Some(1_000_000_002));
        let split = |before, after| {
            let (before, after) = (Rule::length(1, before), Rule::length(1, after));
            Rule::split('@', before, after)
        };
        let pattern = pattern("(?s)^[^@]+@.+$", true);
        let first = split(Some(4_294_967_295), None).unwrap_or_else(Rule::any);
        assert_eq!(count(&first, &pattern), Some(4_294_967_298));
        let second = split(None, Some(255)).unwrap_or_else(Rule::any);
        assert_eq!(count(&second, &pattern), Some(258));
        assert_eq!(split(None, Some(4_294_967_295)), None);
        let endless = Rule::length(most, None);
        assert_eq!(count(&endless, &Rule::length(most, Some(most))), None);
        let twice = open
            .and(&Rule::beyond(set("a")))
            .and(&Rule::beyond(set("b")));
        let once = open.and(&Rule::beyond(set("a")));
        let (text, _) = first_difference(&twice, &once)
            .ok()
            .flatten()
            .unwrap_or_default();
        assert_ne!(twice.accepts(&text), once.accepts(&text));
        // A list and a pattern can be the same rule.
        let list = Rule::listed(["a".to_owned(), "b".to_owned()]);
        let short = Rule::every(set("ab")).and(&Rule::length(1, Some(1)));
        assert_eq!(first_difference(&list, &short), Ok(None));
    }
}
