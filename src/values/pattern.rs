//! A regular expression as a machine that reads one character at a time.

use std::collections::BTreeSet;

use regex_syntax::hir::{Class, Hir, HirKind, Look};

use crate::values::rule::Set;

type Places = BTreeSet<usize>;

/// Every character of the expression is a place, counted from 1. Place 0 is before the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    sets: Vec<Set>,
    /// By place: which places can follow.
    next: Vec<Places>,
    /// Where a text can end.
    last: Places,
    /// Where it can end, and also after any other characters.
    done: Places,
}

/// A part of an expression: how it can start and end, and whether it can be empty.
#[derive(Debug, Clone, Default)]
struct Part {
    first: Places,
    last: Places,
    is_optional: bool,
}

/// The ways through an expression, so that `^` and `$` are not inside of a group. `^a$|^b$` comes
/// from the parser as `^(a$|b$)`.
fn branches(hir: &Hir) -> Option<Vec<Vec<&Hir>>> {
    const MOST: usize = 100;
    let mut found = Vec::new();
    let mut open = vec![vec![hir]];
    while let Some(parts) = open.pop() {
        if found.len() + open.len() > MOST {
            return None;
        }
        let inner = parts.iter().enumerate().find_map(|(at, part)| {
            let ways: Vec<Vec<&Hir>> = match part.kind() {
                _ if part.properties().look_set().is_empty() => return None,
                HirKind::Alternation(ways) => ways.iter().map(|way| vec![way]).collect(),
                HirKind::Concat(parts) => vec![parts.iter().collect()],
                HirKind::Capture(group) => vec![vec![&*group.sub]],
                _ => return None,
            };
            Some((at, ways))
        });
        match inner {
            Some((at, ways)) => open.extend(
                ways.into_iter()
                    .rev()
                    .map(|way| [&parts[..at], &way, &parts[at + 1..]].concat()),
            ),
            // A single `abc` or `a+` can hold more parts, which `part` reads.
            None => found.push(parts),
        }
    }
    Some(found)
}

impl Pattern {
    /// shortcut: long repetitions of a group make the machine slow, raise this if one is refused.
    const LARGEST: usize = 600;

    /// Texts that the expression finds a match in. Nothing if it looks around in its middle, or
    /// is too large.
    pub fn new(hir: &Hir) -> Option<Self> {
        let mut pattern = Self {
            sets: Vec::new(),
            next: vec![Places::new()],
            last: Places::new(),
            done: Places::new(),
        };
        let parts: Vec<Part> = branches(hir)?
            .iter()
            .map(|branch| pattern.branch(branch))
            .collect::<Option<_>>()?;
        let whole = either(&parts);
        pattern.last = whole.last;
        if whole.is_optional {
            pattern.last.insert(0);
        }
        *pattern.next.first_mut()? = whole.first;
        let has = |from: usize, to: usize| pattern.next.get(from).is_some_and(|n| n.contains(&to));
        let is_loop = |at: &usize| {
            let set = pattern.sets.get(at.wrapping_sub(1));
            has(*at, *at) && set.is_some_and(|set| *set == Set::all())
        };
        let loops: Vec<_> = pattern.last.iter().copied().filter(is_loop).collect();
        let is_done = |at: &usize| loops.iter().any(|one| has(*at, *one));
        pattern.done = pattern.last.iter().copied().filter(is_done).collect();
        Some(pattern)
    }

    /// Without `^` or `$`, there can be anything before or after the match.
    fn branch(&mut self, parts: &[&Hir]) -> Option<Part> {
        let is_look =
            |part: &Hir, look: Look| matches!(part.kind(), HirKind::Look(found) if *found == look);
        let starts = parts
            .iter()
            .take_while(|part| is_look(part, Look::Start))
            .count();
        let parts = &parts[starts..];
        let ends = parts
            .iter()
            .rev()
            .take_while(|part| is_look(part, Look::End))
            .count();
        let parts = &parts[..parts.len() - ends];
        let mut whole = Part {
            is_optional: true,
            ..Part::default()
        };
        if starts == 0 {
            whole = self.anything()?;
        }
        for part in parts {
            let part = self.part(part)?;
            whole = self.then(&whole, &part);
        }
        if ends == 0 {
            let rest = self.anything()?;
            whole = self.then(&whole, &rest);
        }
        Some(whole)
    }

    fn anything(&mut self) -> Option<Part> {
        let one = self.character(Set::all())?;
        Some(self.repeated(&one))
    }

    fn character(&mut self, set: Set) -> Option<Part> {
        self.sets.push(set);
        self.next.push(Places::new());
        let place = Places::from([self.sets.len()]);
        (self.sets.len() <= Self::LARGEST).then(|| Part {
            first: place.clone(),
            last: place,
            is_optional: false,
        })
    }

    fn then(&mut self, a: &Part, b: &Part) -> Part {
        self.connect(&a.last, &b.first);
        let join = |a: &Places, b: &Places, both: bool| {
            if both {
                a.union(b).copied().collect()
            } else {
                a.clone()
            }
        };
        Part {
            first: join(&a.first, &b.first, a.is_optional),
            last: join(&b.last, &a.last, b.is_optional),
            is_optional: a.is_optional && b.is_optional,
        }
    }

    /// Any number of times, also none.
    fn repeated(&mut self, part: &Part) -> Part {
        self.connect(&part.last, &part.first);
        Part {
            is_optional: true,
            ..part.clone()
        }
    }

    fn connect(&mut self, from: &Places, to: &Places) {
        from.iter().for_each(|place| {
            if let Some(next) = self.next.get_mut(*place) {
                next.extend(to);
            }
        });
    }

    fn part(&mut self, hir: &Hir) -> Option<Part> {
        let empty = Part {
            is_optional: true,
            ..Part::default()
        };
        match hir.kind() {
            HirKind::Empty => Some(empty),
            HirKind::Literal(literal) => {
                std::str::from_utf8(&literal.0)
                    .ok()?
                    .chars()
                    .try_fold(empty, |whole, c| {
                        let part = self.character(Set::new([(u32::from(c), u32::from(c))]))?;
                        Some(self.then(&whole, &part))
                    })
            }
            HirKind::Class(_) => self.character(character(hir)?),
            HirKind::Capture(group) => self.part(&group.sub),
            HirKind::Concat(parts) => parts.iter().try_fold(empty, |whole, part| {
                let part = self.part(part)?;
                Some(self.then(&whole, &part))
            }),
            HirKind::Alternation(parts) => {
                let parts: Vec<_> = parts
                    .iter()
                    .map(|part| self.part(part))
                    .collect::<Option<_>>()?;
                Some(either(&parts))
            }
            HirKind::Repetition(repetition) => {
                let mut whole = empty.clone();
                for _ in 0..repetition.min {
                    let part = self.part(&repetition.sub)?;
                    whole = self.then(&whole, &part);
                }
                let Some(max) = repetition.max else {
                    let part = self.part(&repetition.sub)?;
                    let more = self.repeated(&part);
                    return Some(self.then(&whole, &more));
                };
                // `a{0,3}` is read as `(a(a(a)?)?)?`. In `a?a?a?`, a text is at many places at once.
                let copies = (repetition.min..max).map(|_| self.part(&repetition.sub));
                let copies = copies.collect::<Option<Vec<_>>>()?;
                let more = copies.iter().rev().fold(empty, |more, copy| Part {
                    is_optional: true,
                    ..self.then(copy, &more)
                });
                Some(self.then(&whole, &more))
            }
            HirKind::Look(_) => None,
        }
    }

    /// The characters of the longest text. Nothing if there is no limit.
    pub fn longest(&self) -> Option<usize> {
        // A place comes after those before it, so a way back is a loop.
        let mut after = vec![0; self.next.len()];
        for (at, next) in self.next.iter().enumerate().rev() {
            if next.first().is_some_and(|first| *first <= at) {
                return None;
            }
            let ways = next.iter().filter_map(|place| after.get(*place));
            let longest = ways.max().map_or(0, |most: &usize| most + 1);
            *after.get_mut(at)? = longest;
        }
        after.first().copied()
    }

    pub fn start() -> Places {
        Places::from([0])
    }

    pub fn step(&self, places: &Places, c: char) -> Places {
        places
            .iter()
            .filter_map(|place| self.next.get(*place))
            .flatten()
            .filter(|place| self.sets.get(**place - 1).is_some_and(|set| set.has(c)))
            .copied()
            .collect()
    }

    pub fn ends(&self, places: &Places) -> bool {
        !places.is_disjoint(&self.last)
    }

    /// Whether every longer text matches too.
    pub fn is_done(&self, places: &Places) -> bool {
        !places.is_disjoint(&self.done)
    }

    pub fn sets(&self) -> impl Iterator<Item = &Set> {
        self.sets.iter()
    }
}

fn either(parts: &[Part]) -> Part {
    Part {
        first: parts.iter().flat_map(|part| &part.first).copied().collect(),
        last: parts.iter().flat_map(|part| &part.last).copied().collect(),
        is_optional: parts.iter().any(|part| part.is_optional),
    }
}

/// The set, if the expression is about one character.
pub fn character(hir: &Hir) -> Option<Set> {
    match hir.kind() {
        HirKind::Class(Class::Unicode(class)) => {
            Some(Set::new(class.iter().map(|range| {
                (u32::from(range.start()), u32::from(range.end()))
            })))
        }
        HirKind::Class(Class::Bytes(class)) => {
            let set = Set::new(
                class
                    .iter()
                    .map(|range| (range.start().into(), range.end().into())),
            );
            set.is_ascii().then_some(set)
        }
        HirKind::Literal(literal) => {
            let mut chars = std::str::from_utf8(&literal.0).ok()?.chars();
            let one = u32::from(chars.next()?);
            chars.next().is_none().then(|| Set::new([(one, one)]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_text_of_a_pattern_is_known() {
        let cases = [
            ("^[a-z]{1,40}$", Some(40)),
            ("^(ab|c)-[0-9]{2}$", Some(5)),
            ("^$", Some(0)),
            ("^[a-z]+$", None),
            ("^a(bc)*$", None),
            ("[a-z]{3}", None),
        ];
        for (text, longest) in cases {
            let hir = regex_syntax::parse(text).ok();
            let pattern = hir.and_then(|hir| Pattern::new(&hir));
            assert_eq!(pattern.map(|one| one.longest()), Some(longest), "{text}");
        }
    }
}
