//! Texts that MySQL and MariaDB can take for the same. They take `é` for `e` and `ß` for `ss`, but how
//! far that goes depends on the collation. So nothing here is certain, other than a no.

use crate::values::pattern::Pattern;
use crate::values::rule::Rule;

/// Letters that people also write as one. The databases have more of them, such as `⑩` for `10`.
/// shortcut: those only count if a list has the single one. Add them here if a table stores them. `th` and
/// `ue` are one letter only for a few languages. Look at the name of the collation if somebody misses a
/// line about a query for a text that is too long.
const JOINED: [&str; 17] = [
    "...", "ffi", "ffl", "aa", "ae", "dz", "ff", "fi", "fl", "ij", "lj", "nj", "oe", "ss", "st",
    "th", "ue",
];

/// From here on are signs such as `…` and `℡`, which stand for up to four letters.
const SIGNS: char = '\u{2000}';

/// Every character that is not plain, for a pattern.
const OTHERS: &str = "[[^ -~а-яА-Яα-ωΑ-Ω一-鿿가-힣]йЙς]";

/// Whether every collation that ignores capitals tells this small letter from all others like it.
/// shortcut: those for Latin, Lithuanian and Latvian also take `i` for `j` or `y`. Look at the name of
/// the collation if a real table has one of them.
fn is_plain(c: char) -> bool {
    match c {
        'й' | 'ς' => false,
        ' '..='~' | 'а'..='я' | 'α'..='ω' | '一'..='鿿' | '가'..='힣' => true,
        _ => false,
    }
}

pub(super) fn has_other_letters(text: &str) -> bool {
    !text.chars().all(is_plain)
}

/// Whether a letter that is not plain can be the same as this text.
fn can_be(c: char, text: &[char]) -> bool {
    match text {
        // Such as an accent of its own behind the letter.
        [] => !c.is_alphabetic(),
        [_] => true,
        _ => c >= SIGNS || JOINED.contains(&text.iter().collect::<String>().as_str()),
    }
}

/// Whether a database can take the texts for the same. Both have small letters.
pub(super) fn may_be_equal(a: &str, b: &str) -> bool {
    const MOST: usize = 4;
    if a == b || !(has_other_letters(a) || has_other_letters(b)) {
        return a == b;
    }
    let [a, b] = [a, b].map(|text| text.chars().collect::<Vec<_>>());
    // Whether the first characters of both, as many as the place says, can be the same.
    let mut fits = vec![vec![false; b.len() + 1]; a.len() + 1];
    fits[0][0] = true;
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if !fits[i][j] {
                continue;
            }
            let (own, other) = (a.get(i), b.get(j));
            if own.is_some() && own == other {
                fits[i + 1][j + 1] = true;
            }
            if let Some(own) = own.filter(|c| !is_plain(**c)) {
                let ends = j..=b.len().min(j + MOST);
                ends.filter(|to| can_be(*own, &b[j..*to]))
                    .for_each(|to| fits[i + 1][to] = true);
            }
            if let Some(other) = other.filter(|c| !is_plain(**c)) {
                let ends = i..=a.len().min(i + MOST);
                ends.filter(|to| can_be(*other, &a[i..*to]))
                    .for_each(|to| fits[to][j + 1] = true);
            }
        }
    }
    fits[a.len()][b.len()]
}

/// Every text that a database can take for this one, which has small letters. `end` is the pattern for
/// what can follow. Nothing if it is too long.
pub(super) fn similar(text: &str, end: &str) -> Option<Rule> {
    let all_joined = JOINED.map(regex_syntax::escape).join("|");
    let all_joined = format!("(?i:{all_joined})");
    let mut pattern = String::from("^");
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let joined = JOINED.iter().find(|joined| rest.starts_with(**joined));
        let own = joined.map_or(&rest[..c.len_utf8()], |joined| joined);
        let letters = own.chars().map(|c| match is_plain(c) {
            true => {
                let [small, large] = [c.to_string(), c.to_uppercase().to_string()];
                let [small, large] = [small, large].map(|c| regex_syntax::escape(&c));
                format!("(?:{small}|{large}|{OTHERS})")
            }
            // The same as in `can_be`.
            false => {
                let least = usize::from(c.is_alphabetic());
                let most = if c >= SIGNS { 4 } else { 1 };
                format!("(?:(?s:.{{{least},{most}}})|{all_joined})")
            }
        });
        let letters: String = letters.collect();
        pattern += &match joined {
            Some(_) => format!("(?:{letters}|{OTHERS})"),
            None => letters,
        };
        rest = &rest[own.len()..];
    }
    let pattern = Pattern::new(&regex_syntax::parse(&(pattern + end)).ok()?)?;
    Some(Rule::pattern(pattern, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pairs come from MySQL 8.4 and MariaDB 11.4.
    #[test]
    fn texts_that_can_be_the_same_are_known() {
        for (a, b, is_same) in [
            ("café", "cafe", true),
            ("straße", "strasse", true),
            ("æon", "aeon", true),
            ("wait…", "wait...", true),
            ("всё", "все", true),
            ("é", "xyz", false),
            ("café", "caf", false),
            ("café", "bar", false),
            ("школа", "дача", false),
            ("二", "三", false),
            ("open", "closed", false),
        ] {
            for (a, b) in [(a, b), (b, a)] {
                assert_eq!(may_be_equal(a, b), is_same, "{a} {b}");
                let all = similar(a, "$");
                assert_eq!(all.map(|all| all.accepts(b)), Some(is_same), "{a} {b}");
            }
        }
        // Here the accent is a character of its own.
        assert!(may_be_equal("cafe\u{301}", "café") && may_be_equal("cafe\u{301}", "cafe"));
        let all = similar("offices", " *$");
        assert!(all.is_some_and(|all| all.accepts("OﬃCÉs  ") && !all.accepts("offics")));
    }
}
