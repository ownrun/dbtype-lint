//! Rules of a database that ignores capitals. There, a word in a list stands for every spelling of
//! it. All other conditions count capitals, as the reader refuses those that do not.

use std::collections::{BTreeMap, BTreeSet};

use crate::values::pattern::Pattern;
use crate::values::rule::search::shortest;
use crate::values::rule::similar::{may_be_equal, similar};
use crate::values::rule::{Case, Rule};

/// The same text for all spellings of a word.
pub type Fold<'a> = &'a dyn Fn(&str) -> String;

/// The pattern for what can follow a text that the database takes for the same.
fn end(fold: Fold<'_>) -> &'static str {
    if fold(" ").is_empty() { " *$" } else { "$" }
}

/// Every text that only differs from this one in the capitals, and in spaces at its end if those do
/// not count.
fn spellings(text: &str, fold: Fold<'_>) -> Option<Rule> {
    let end = end(fold);
    let text = match end {
        "$" => text,
        _ => text.trim_end_matches(' '),
    };
    let letters = text.chars().map(|c| {
        let own = c.to_string();
        let others = [own.to_lowercase(), own.to_uppercase()];
        let others = others.iter().filter(|other| fold(other) == fold(&own));
        let all: BTreeSet<_> = others
            .chain([&own])
            .map(|c| regex_syntax::escape(c))
            .collect();
        format!("(?:{})", Vec::from_iter(all).join("|"))
    });
    let pattern = format!("^(?:{}){end}", letters.collect::<String>());
    let pattern = Pattern::new(&regex_syntax::parse(&pattern).ok()?)?;
    Some(Rule::pattern(pattern, true))
}

impl Rule {
    /// The shortest text of the rule.
    fn example(&self) -> Option<String> {
        let found = shortest(self, &Self(Vec::new()), |a, _| a).ok()?;
        Some(found?.0)
    }

    /// What is left of the rule for the spellings of one text. With `is_loose`, as everywhere here,
    /// texts that the database only may take for the same count too.
    fn about(&self, text: &str, fold: Fold<'_>, is_loose: bool) -> Self {
        let folded = fold(text);
        let is_same = |word: &String| {
            let word = fold(word);
            word == folded || (is_loose && may_be_equal(&word, &folded))
        };
        let is_in = |words: &BTreeSet<String>| words.iter().any(is_same);
        let cases = self.0.iter();
        let cases = cases.filter(|case| case.listed.as_ref().is_none_or(is_in));
        let cases = cases.map(|case| Case {
            apart: case
                .apart
                .iter()
                .map(|rule| rule.about(text, fold, is_loose))
                .collect(),
            ..case.without_list()
        });
        Self(cases.collect())
    }

    /// Whether the database takes the text as it is written.
    pub fn takes(&self, text: &str, fold: Fold<'_>, is_loose: bool) -> bool {
        self.about(text, fold, is_loose).accepts(text)
    }

    /// Whether the database takes some spelling of the text, so that a query can find it.
    pub fn takes_a_spelling(&self, text: &str, fold: Fold<'_>, is_loose: bool) -> bool {
        let rule = self.about(text, fold, is_loose);
        let all = || match is_loose {
            true => similar(&fold(text), end(fold)),
            false => spellings(text, fold),
        };
        // If a spelling cannot be looked for, nothing is said against the text.
        let is_found =
            |all: Rule| shortest(&rule.and(&all), &Self(Vec::new()), |a, _| a) != Ok(None);
        rule.accepts(text) || (!rule.0.is_empty() && all().is_none_or(is_found))
    }

    pub(crate) fn words(&self) -> Vec<&String> {
        let cases = self.0.iter();
        let words = cases.flat_map(|case| {
            let apart = case.apart.iter().flat_map(Self::words);
            case.listed.iter().flatten().chain(apart)
        });
        words.collect()
    }

    /// The same rule with the words of its lists in the spellings of the code, if the database takes
    /// those. Then the rules can be compared exactly.
    pub fn spelled_like(&self, code: &Self, fold: Fold<'_>, is_loose: bool) -> Self {
        let mut known: BTreeMap<String, BTreeSet<&String>> = BTreeMap::new();
        for word in code.words() {
            known.entry(fold(word)).or_default().insert(word);
        }
        if is_loose {
            let own: BTreeSet<_> = self.words().into_iter().map(|word| fold(word)).collect();
            let others = code.words().into_iter().map(|word| (fold(word), word));
            let others = others.map(|(folded, word)| (own.contains(&folded), folded, word));
            let others: Vec<_> = others.collect();
            // With two lists, it can be a word of only one of them.
            let is_split = self.0.iter().any(|case| !case.apart.is_empty());
            for word in &own {
                // A word that both have needs no other.
                let is_shared = !is_split && known.contains_key(word);
                let similar = others.iter().filter(|(is_own, other, _)| {
                    !(is_shared && *is_own) && may_be_equal(word, other)
                });
                let similar: Vec<_> = similar.map(|(_, _, written)| *written).collect();
                known.entry(word.clone()).or_default().extend(similar);
            }
        }
        self.spelled(code, &known, fold)
    }

    fn spelled(
        &self,
        code: &Self,
        known: &BTreeMap<String, BTreeSet<&String>>,
        fold: Fold<'_>,
    ) -> Self {
        let rests = self.0.iter().map(|case| {
            let apart = case.apart.iter();
            let apart = apart.map(|rule| rule.spelled(code, known, fold));
            Self::from(Case {
                apart: apart.collect(),
                ..case.without_list()
            })
        });
        let rests: Vec<_> = rests.collect();
        // The words that the code has too, in its spellings, and what all spellings have in common.
        let shared = self.0.iter().zip(&rests).map(|(case, rest)| {
            let words = case.listed.iter().flatten().flat_map(|word| {
                let folded = fold(word);
                let others = [word.clone(), word.to_lowercase(), word.to_uppercase()];
                let others = others.into_iter().filter(|other| fold(other) == folded);
                let written = known.get(&folded).into_iter().flatten().copied().cloned();
                let mut all: Vec<_> = written.chain(others).collect();
                all.retain(|text| code.accepts(text) && rest.accepts(text));
                all.into_iter().map(move |text| (folded.clone(), text))
            });
            words.collect::<Vec<_>>()
        });
        let shared: Vec<_> = shared.collect();
        let found = shared.iter().flatten().map(|(folded, _)| folded.clone());
        let mut seen: BTreeSet<_> = found.collect();
        let cases = self.0.iter().zip(rests).zip(shared);
        let cases = cases.flat_map(|((case, rest), shared)| {
            let Some(words) = &case.listed else {
                return rest.0;
            };
            let mut listed: BTreeSet<_> = shared.into_iter().map(|(_, text)| text).collect();
            for word in words {
                let folded = fold(word);
                if seen.contains(&folded) {
                    continue;
                }
                // The code has no spelling of it, so any one shows the difference.
                let own = rest.accepts(word).then(|| word.clone());
                let other = || rest.and(&spellings(word, fold)?).example();
                if let Some(found) = own.or_else(other) {
                    seen.insert(folded);
                    listed.insert(found);
                }
            }
            let case = Case {
                listed: Some(listed),
                ..Case::any()
            };
            vec![case]
        });
        Self(cases.collect())
    }
}

impl Case {
    fn without_list(&self) -> Self {
        Self {
            listed: None,
            ..self.clone()
        }
    }
}
