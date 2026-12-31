//! What differs between two rules, in words.

use std::collections::BTreeSet;

use crate::values::rule::{Case, Rule, Set, TooLarge, beyond, first_difference};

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

impl Case {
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

/// Longer texts are not shown.
pub(super) const SHOWN: usize = 40;

/// A text of `count` characters for a message.
pub fn quoted(text: &str, count: usize) -> String {
    if count > SHOWN {
        format!("a text of {count} characters")
    } else {
        format!("{text:?}")
    }
}

/// What differs between two rules, in words. Empty if they accept the same texts.
pub fn differences(sql: &Rule, rust: &Rule, code: &str) -> Result<Vec<String>, TooLarge> {
    let examples: Vec<_> = [("SQL", beyond(sql, rust)?), (code, beyond(rust, sql)?)]
        .into_iter()
        .filter_map(|(side, text)| Some(format!("example: only {side} accepts {}", text?)))
        .collect();
    if examples.is_empty() {
        return Ok(Vec::new());
    }
    if first_difference(sql, &Rule::any()) == Ok(None) {
        return Ok(vec!["SQL allows every text".to_owned()]);
    }
    let mut found = match (&sql.0[..], &rust.0[..]) {
        ([sql], [rust])
            if [sql, rust].iter().all(|one| {
                one.listed.is_some() || (one.patterns.is_empty() && one.apart.is_empty())
            }) =>
        {
            describe(&sql.clone().normal(), &rust.clone().normal(), code)
        }
        // The examples say more than a description of several cases or of a pattern.
        _ => Vec::new(),
    };
    found.extend(examples);
    Ok(found)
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
