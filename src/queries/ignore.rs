//! Comments such as `// dbtype-lint: ignore unknown-column`, next to the SQL that they are about.

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;

use crate::report::{Finding, Kind, Place};

/// What the checks of SQL in the code are called, and those that are always a `maybe`.
pub const RULES: &[&str] = &[
    "broken-sql",
    "conflict-key",
    "dropped-table",
    "guessed-type",
    "impossible-value",
    "missing-value",
    "null-comparison",
    "refused-value",
    "text-length",
    "unknown-column",
    "unread-table",
    "value-count",
];

/// These are about a column and a type in the code, and both can have the comment.
pub const MAYBE: &[&str] = &["guessed-type", "text-length"];

struct Comment<'a> {
    rule: &'a str,
    place: Place,
    is_used: Cell<bool>,
}

/// The comments of one file.
pub struct Ignores<'a>(Vec<Comment<'a>>);

impl<'a> Ignores<'a> {
    pub fn new(path: &Arc<Path>, text: &'a str) -> Self {
        const START: &str = "dbtype-lint: ignore";
        let mut found = Vec::new();
        for (at, line) in text.lines().enumerate() {
            let Some((before, rules)) = line.split_once(START) else {
                continue;
            };
            let is_comment = ["//", "--", "#", "*"]
                .iter()
                .any(|one| before.contains(one));
            if !is_comment {
                continue;
            }
            let place = Place {
                path: Arc::clone(path),
                line: at + 1,
                column: before.chars().count() + 1,
                width: START.len(),
            };
            // The first word that is no rule can be the reason.
            let words = rules.split([' ', ',', ':']).filter(|word| !word.is_empty());
            let mut rules: Vec<_> = words.take_while(|word| RULES.contains(word)).collect();
            if rules.is_empty() {
                rules.push("");
            }
            found.extend(rules.into_iter().map(|rule| Comment {
                rule,
                place: place.clone(),
                is_used: Cell::new(false),
            }));
        }
        Self(found)
    }

    /// Whether a comment is on one of the lines, or right above it.
    pub fn has(&self, rule: &str, lines: [usize; 2]) -> bool {
        let is_near = |line: usize| lines.iter().any(|one| line == *one || line + 1 == *one);
        let mut own = self.0.iter();
        let own = own.find(|one| one.rule == rule && is_near(one.place.line));
        own.inspect(|one| one.is_used.set(true)).is_some()
    }

    /// Whether a comment next to one of the places hides the finding.
    pub fn hides(&self, path: &Path, finding: &Finding) -> bool {
        let mut places = finding.places.iter().map(|(place, _)| place);
        let Some(rule) = finding.rule.filter(|_| !self.0.is_empty()) else {
            return false;
        };
        places.any(|place| *place.path == *path && self.has(rule, [place.line; 2]))
    }

    /// So that nobody keeps a comment that hides nothing.
    pub fn unused(self) -> impl Iterator<Item = Finding> {
        // A run with other code or another database can need these comments.
        let is_unused = |one: &Comment<'_>| !one.is_used.get() && !MAYBE.contains(&one.rule);
        let unused = self.0.into_iter().filter(is_unused);
        unused.map(|one| {
            let (title, label, notes) = match one.rule {
                "" => (
                    "this comment names no rule".to_owned(),
                    "write the name of a rule after it",
                    vec![format!("the rules are {}", RULES.join(", "))],
                ),
                rule => (
                    format!("nothing here breaks the rule {rule}"),
                    "delete it",
                    Vec::new(),
                ),
            };
            Finding {
                kind: Kind::Outdated,
                rule: None,
                title,
                places: vec![(one.place, label.to_owned())],
                notes,
            }
        })
    }
}
