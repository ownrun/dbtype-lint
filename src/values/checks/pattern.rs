//! Read the patterns of other languages.

use regex_syntax::hir::{Class, Hir, HirKind, Look};

use crate::values::checks::Test;
use crate::values::pattern::{Pattern, character};
use crate::values::rule::{Rule, Set};

impl Test {
    /// Whether the text has this part at its start, at its end or anywhere.
    pub fn part(text: &str, at_start: bool, at_end: bool) -> Option<Self> {
        let look = |wanted: bool, look: Look| wanted.then(|| Hir::look(look));
        let parts = look(at_start, Look::Start)
            .into_iter()
            .chain([Hir::literal(text.as_bytes())])
            .chain(look(at_end, Look::End));
        Self::matching(&Hir::concat(parts.collect()))
    }

    fn matching(hir: &Hir) -> Option<Self> {
        let pattern = Pattern::new(hir)?;
        Some(Self::texts(
            Rule::pattern(pattern.clone(), true),
            Rule::pattern(pattern, false),
        ))
    }

    /// A pattern of Go.
    pub fn go_pattern(text: &str) -> Option<Self> {
        let hir = regex_syntax::parse(&plain_pattern(text, false, false)?).ok()?;
        Self::matching(&hir)
    }

    /// A pattern of JavaScript, with its flags.
    pub fn js_pattern(text: &str, flags: &str) -> Option<Self> {
        // With `g` or `y`, a second test starts where the first one ended.
        if flags.chars().any(|flag| !"isu".contains(flag)) {
            return None;
        }
        let is_unicode = flags.contains('u');
        let mut plain = plain_pattern(text, true, flags.contains('s'))?;
        if flags.contains('i') {
            // Without `u`, no letter outside of ASCII is the capital of one inside.
            let group = if is_unicode { "(?i)" } else { "(?i-u)" };
            plain.insert_str(0, group);
        }
        let hir = regex_syntax::parse(&plain).ok()?;
        // Without `u`, an emoji is two characters. It is in every set such as `[^a]`.
        let is_one = matches!(hir.kind(), HirKind::Class(_));
        if !is_unicode && !is_one && has_emoji(&hir) {
            return None;
        }
        Self::matching(&hir)
    }

    /// A pattern of Java that has to fit the whole text.
    pub fn java_pattern(text: &str) -> Option<Self> {
        // `[^...]` without the end, as Java has them.
        const SPACE: &str = r"\t\n\x0B\f\r ";
        const LINE_ENDS: &str = r"\n\r\x{85}\x{2028}\x{2029}";
        let mut found = String::from("^(?:");
        let mut is_in_set = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let next = chars.peek().copied();
            match c {
                '\\' => match chars.next()? {
                    's' if is_in_set => found.push_str(SPACE),
                    's' => found.push_str(&format!("[{SPACE}]")),
                    'S' if !is_in_set => found.push_str(&format!("[^{SPACE}]")),
                    c if "dDwWnrtf".contains(c) || c.is_ascii_punctuation() => {
                        found.extend(['\\', c]);
                    }
                    _ => return None,
                },
                // `[a[b]]` and `[a&&b]` are more than a list.
                '[' if is_in_set => return None,
                '&' if is_in_set && next == Some('&') => return None,
                '[' | ']' => {
                    is_in_set = c == '[';
                    found.push(c);
                }
                '.' if !is_in_set => found.push_str(&format!("[^{LINE_ENDS}]")),
                // `a++` never gives back what it took.
                '*' | '+' | '?' | '}' if !is_in_set && next == Some('+') => return None,
                '(' if !is_in_set && next == Some('?') => {
                    chars.next();
                    chars.next_if_eq(&':')?;
                    found.push_str("(?:");
                }
                c => found.push(c),
            }
        }
        Self::js_pattern(&(found + ")$"), "u")
    }
}

/// The pattern in the words of `regex_syntax`. Nothing if the linter does not know a part.
fn plain_pattern(text: &str, is_js: bool, takes_lines: bool) -> Option<String> {
    let space = if is_js {
        r"\t-\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}"
    } else {
        r"\t\n\f\r "
    };
    let mut found = String::new();
    let mut is_in_set = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'd' => found.push_str("[0-9]"),
                'D' => found.push_str("[^0-9]"),
                'w' => found.push_str("[0-9A-Za-z_]"),
                'W' => found.push_str("[^0-9A-Za-z_]"),
                's' => found.push_str(&format!("[{space}]")),
                'S' => found.push_str(&format!("[^{space}]")),
                c @ ('n' | 'r' | 't' | 'f' | 'v' | 'x') => found.extend(['\\', c]),
                'u' if is_js && chars.peek() != Some(&'{') => found.push_str("\\u"),
                c @ ('A' | 'z' | 'p' | 'P') if !is_js => found.extend(['\\', c]),
                c if c.is_ascii_punctuation() => {
                    found.push_str(&regex_syntax::escape(&c.to_string()));
                }
                _ => return None,
            },
            '[' if !is_in_set => {
                is_in_set = true;
                found.push('[');
                found.extend(chars.next_if_eq(&'^'));
                if chars.next_if_eq(&']').is_some() {
                    // In JavaScript, this is the end of an empty set.
                    found.push_str((!is_js).then_some("\\]")?);
                }
            }
            // `[[:alpha:]]`
            '[' if !is_js && chars.peek() == Some(&':') => {
                found.push('[');
                found.extend(chars.by_ref().take_while(|c| *c != ']'));
                found.push(']');
            }
            ']' if is_in_set => {
                is_in_set = false;
                found.push(']');
            }
            '-' if is_in_set && chars.peek() == Some(&'-') => return None,
            '[' | '&' | '~' if is_in_set => found.extend(['\\', c]),
            '.' if !is_in_set && is_js && takes_lines => found.push_str("(?s:.)"),
            '.' if !is_in_set && is_js => found.push_str(r"[^\n\r\x{2028}\x{2029}]"),
            '{' if !is_in_set && chars.peek() == Some(&',') => return None,
            c => found.push(c),
        }
    }
    Some(found)
}

fn has_emoji(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Class(Class::Unicode(set)) => set.iter().any(|range| range.end() > '\u{FFFF}'),
        HirKind::Literal(text) => {
            let text = String::from_utf8_lossy(&text.0);
            text.chars().any(|c| c > '\u{FFFF}')
        }
        HirKind::Repetition(inner) => has_emoji(&inner.sub),
        HirKind::Capture(inner) => has_emoji(&inner.sub),
        HirKind::Concat(parts) | HirKind::Alternation(parts) => parts.iter().any(has_emoji),
        HirKind::Class(Class::Bytes(_)) | HirKind::Empty | HirKind::Look(_) => false,
    }
}

/// A class of characters such as `\p{L}`.
pub fn class(text: &str) -> Option<Set> {
    character(&regex_syntax::parse(text).ok()?)
}
