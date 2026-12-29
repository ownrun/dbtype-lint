//! What a function lets through that checks a value, in other languages than Rust.

use std::cell::Cell;
use std::collections::BTreeSet;

use regex_syntax::hir::{Class, Hir, HirKind, Look};

use crate::Values;
use crate::code::{Literal, values_of};
use crate::report::{Place, Unreadable};
use crate::rust::Reading;
use crate::values::amount::Amounts;
use crate::values::pattern::{Pattern, character};
use crate::values::rule::{Rule, Set};

/// A condition about the value.
#[derive(Debug, Clone)]
pub enum Test {
    Always,
    Never,
    Not(Box<Test>),
    Both(Box<Test>, Box<Test>),
    Either(Box<Test>, Box<Test>),
    /// The values with the answer yes, and those with the answer no.
    Is(Values, Values),
    /// The values with the answer yes. The others are not known.
    Only(Values, Unreadable),
    /// A length, and how many of its units a character has at most.
    Length(Amounts, i128, Place),
    Unread(Unreadable),
}

impl Test {
    pub fn not(self) -> Self {
        match self {
            Self::Always => Self::Never,
            Self::Never => Self::Always,
            Self::Not(inner) => *inner,
            other => Self::Not(Box::new(other)),
        }
    }

    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Never, _) | (_, Self::Never) => Self::Never,
            (Self::Always, one) | (one, Self::Always) => one,
            (one, two) => Self::Both(Box::new(one), Box::new(two)),
        }
    }

    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Always, _) | (_, Self::Always) => Self::Always,
            (Self::Never, one) | (one, Self::Never) => one,
            (one, two) => Self::Either(Box::new(one), Box::new(two)),
        }
    }

    pub fn number(amounts: &Amounts) -> Self {
        Self::Is(
            Values::Number(amounts.clone()),
            Values::Number(amounts.not()),
        )
    }

    /// The length in characters.
    pub fn length(amounts: &Amounts) -> Self {
        Self::texts(Rule::lengths(amounts), Rule::lengths(&amounts.not()))
    }

    /// The length in bytes or in units of UTF-16. Whether a text is empty does not depend on them.
    pub fn units(amounts: Amounts, most: i128, place: Place) -> Self {
        let is_same = |(from, to): (i128, i128)| from <= 1 && (to <= 0 || to == i128::MAX);
        if amounts.ranges().all(is_same) {
            return Self::length(&amounts);
        }
        Self::Length(amounts, most, place)
    }

    pub fn texts(yes: Rule, no: Rule) -> Self {
        Self::Is(Values::Text(yes), Values::Text(no))
    }

    pub fn listed(all: &BTreeSet<Literal>) -> Option<Self> {
        Some(match values_of(all)? {
            Values::Number(amounts) => Self::number(&amounts),
            _ => {
                let words = all.iter().filter_map(|one| match one {
                    Literal::Text(text) => Some(text.clone()),
                    Literal::Number(_) => None,
                });
                let words: Vec<_> = words.collect();
                Self::texts(Rule::listed(words.clone()), Rule::except(words))
            }
        })
    }

    /// Whether every character is in the set.
    pub fn every(set: &Set) -> Self {
        Self::texts(Rule::every(set.clone()), Rule::beyond(set.clone()))
    }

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

    /// The values with this answer, or more if a part cannot be read.
    fn values(&self, answer: bool, eval: &Eval<'_>) -> Values {
        let refuse = |err: &Unreadable| {
            eval.unread
                .set(eval.unread.take().or_else(|| Some(err.clone())));
            eval.all.all()
        };
        let known = |values: &Values| match values.kind() == eval.all.kind() {
            true => values.clone(),
            false => refuse(&Unreadable {
                what: "this compares texts with numbers".to_owned(),
                place: eval.place.clone(),
            }),
        };
        match self {
            Self::Always | Self::Never if matches!(self, Self::Always) == answer => eval.all.all(),
            Self::Always | Self::Never => eval.all.none(),
            Self::Not(inner) => inner.values(!answer, eval),
            Self::Both(one, two) | Self::Either(one, two) => {
                let (one, two) = (one.values(answer, eval), two.values(answer, eval));
                match matches!(self, Self::Both(..)) == answer {
                    true => one.and(&two),
                    false => one.or(&two),
                }
            }
            Self::Is(yes, no) => known(if answer { yes } else { no }),
            Self::Only(yes, _) if answer => known(yes),
            Self::Only(_, err) | Self::Unread(err) => refuse(err),
            Self::Length(amounts, most, place) => {
                let amounts = if answer {
                    amounts.clone()
                } else {
                    amounts.not()
                };
                if eval.is_ascii {
                    return known(&Values::Text(Rule::lengths(&amounts)));
                }
                eval.length
                    .set(eval.length.take().or_else(|| Some((*most, place.clone()))));
                // A text never has more characters than units.
                let ranges = amounts.ranges().filter(|(_, to)| *to >= 0);
                let ranges =
                    ranges.map(|(from, to)| (from.max(0).saturating_add(most - 1) / most, to));
                known(&Values::Text(Rule::lengths(&Amounts::new(ranges))))
            }
        }
    }
}

struct Eval<'a> {
    all: &'a Values,
    place: &'a Place,
    /// Only for ASCII texts, where every unit is a character.
    is_ascii: bool,
    unread: Cell<Option<Unreadable>>,
    length: Cell<Option<(i128, Place)>>,
}

/// One step of a function.
#[derive(Debug, Clone)]
pub enum Step {
    If(Test, Vec<Step>, Vec<Step>),
    /// The function goes on only if this is true.
    Must(Test),
    /// The function ends, and accepts the value if this is true.
    Accept(Test),
    /// The function ends with this value, whatever it got.
    Make(Literal),
    /// The value is cleaned up. These texts stay as they are.
    Clean(Rule, Place),
}

/// What a function gives back: constants, and the values that it got and that pass the test.
struct Outcome {
    made: BTreeSet<Literal>,
    /// Why the function may never come to one of these constants.
    doubt: Option<Unreadable>,
    kept: Test,
}

impl Outcome {
    fn if_it(self, test: Test) -> Self {
        Self {
            made: self.made,
            doubt: self.doubt,
            kept: test.and(self.kept),
        }
    }
}

/// `has_tests` tells whether something has been asked about the value already.
fn outcome(
    steps: &[Step],
    has_tests: bool,
    (left, place): (&Cell<u32>, &Place),
) -> Result<Outcome, Unreadable> {
    let only = |kept: Test| Outcome {
        made: BTreeSet::new(),
        doubt: None,
        kept,
    };
    let Some((step, rest)) = steps.split_first() else {
        return Ok(only(Test::Always));
    };
    Ok(match step {
        Step::Accept(test) => only(test.clone()),
        Step::Make(literal) => Outcome {
            made: BTreeSet::from([literal.clone()]),
            doubt: None,
            kept: Test::Never,
        },
        Step::Must(test) => {
            let mut found = outcome(rest, true, (left, place))?;
            if let Test::Unread(err) = test
                && !found.made.is_empty()
            {
                found.doubt.get_or_insert_with(|| err.clone());
            }
            found.if_it(test.clone())
        }
        Step::Clean(rule, own) => {
            let refuse = |what: &str| Unreadable {
                what: what.to_owned(),
                place: own.clone(),
            };
            if has_tests {
                return Err(refuse("this changes the value after it was checked"));
            }
            let test = Test::Only(
                Values::Text(rule.clone()),
                refuse("cannot tell what this changes"),
            );
            outcome(rest, false, (left, place))?.if_it(test)
        }
        Step::If(_, yes, no) if yes.is_empty() && no.is_empty() => {
            outcome(rest, has_tests, (left, place))?
        }
        Step::If(test, yes, no) => {
            // Both ways go on with the steps after this one.
            let next = |branch: &[Step]| outcome(&[branch, rest].concat(), true, (left, place));
            left.set(left.get().saturating_sub(1));
            if left.get() == 0 {
                return Err(Unreadable {
                    what: "there are too many ways through this function".to_owned(),
                    place: place.clone(),
                });
            }
            let yes = next(yes)?.if_it(test.clone());
            let no = next(no)?.if_it(test.clone().not());
            Outcome {
                made: yes.made.into_iter().chain(no.made).collect(),
                doubt: yes.doubt.or(no.doubt),
                kept: yes.kept.or(no.kept),
            }
        }
    })
}

/// What a function accepts that only answers, or whose answer is all that counts.
pub fn test_of(steps: &[Step], place: &Place) -> Result<Test, Unreadable> {
    let found = outcome(&answered(steps), false, (&Cell::new(1000), place))?;
    Ok(found.kept)
}

/// The steps of a function whose answer counts, and not the value that it makes.
fn answered(steps: &[Step]) -> Vec<Step> {
    let steps = steps.iter().map(|step| match step {
        Step::If(test, yes, no) => Step::If(test.clone(), answered(yes), answered(no)),
        Step::Make(_) => Step::Accept(Test::Always),
        Step::Clean(_, place) => Step::Must(Test::Unread(Unreadable {
            what: "this checks another text than the one that is stored".to_owned(),
            place: place.clone(),
        })),
        other => other.clone(),
    });
    steps.collect()
}

/// The values that a function makes, out of all that it can get. `base` are those of its type.
pub fn reading(
    steps: &[Step],
    (input, base): (&Values, &Values),
    place: &Place,
) -> Result<Reading, Unreadable> {
    let refuse = |what: &str| Unreadable {
        what: what.to_owned(),
        place: place.clone(),
    };
    let found = outcome(steps, false, (&Cell::new(1000), place))?;
    let mut all = Vec::new();
    if let Some(made) = values_of(&found.made) {
        all.push(Reading {
            unread: found.doubt,
            ..Reading::exact(made)
        });
    } else if !found.made.is_empty() {
        return Err(refuse("this function makes texts and numbers"));
    }
    if !matches!(found.kept, Test::Never) {
        all.push(kept(&found.kept, input, place));
    }
    // Such as `int8(n)`, which makes another number of a large one.
    let is_changed = |one: &Reading| {
        one.values.kind() != base.kind() || base.beyond_missing(&one.values).is_some()
    };
    if all.iter().any(is_changed) {
        return Err(refuse("this function makes another value than it checks"));
    }
    let all = all.into_iter().reduce(Reading::or);
    all.ok_or_else(|| refuse("cannot find a value that this function accepts"))
}

fn kept(test: &Test, base: &Values, place: &Place) -> Reading {
    let read = |is_ascii: bool| {
        let eval = Eval {
            all: base,
            place,
            is_ascii,
            unread: Cell::new(None),
            length: Cell::new(None),
        };
        let values = base.and(&test.values(true, &eval));
        (values, eval.unread.into_inner(), eval.length.into_inner())
    };
    let (values, unread, length) = read(false);
    let Some((most, place)) = length else {
        return Reading {
            unread,
            ..Reading::exact(values)
        };
    };
    let (exact, ..) = read(true);
    if matches!(&values, Values::Text(rule) if rule.is_ascii()) {
        return Reading {
            unread,
            ..Reading::exact(exact)
        };
    }
    let unit = if most == 4 { "bytes" } else { "an emoji twice" };
    Reading {
        values,
        ascii: unread.is_none().then(|| exact.and(&Values::ascii())),
        unread: unread.or_else(|| {
            Some(Unreadable {
                what: format!("this counts {unit}, SQL counts characters"),
                place,
            })
        }),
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

/// The numbers for which `x op limit` is true.
pub fn compared_with(op: &str, limit: i128) -> Option<Amounts> {
    Some(match op {
        "==" | "===" => Amounts::one(limit),
        "!=" | "!==" => Amounts::except(limit),
        "<" => Amounts::from(limit).not(),
        "<=" => Amounts::to(limit),
        ">" => Amounts::to(limit).not(),
        ">=" => Amounts::from(limit),
        _ => return None,
    })
}

/// The same comparison with the sides changed.
pub fn turned(op: &str) -> &str {
    match op {
        "<" => ">",
        "<=" => ">=",
        ">" => "<",
        ">=" => "<=",
        same => same,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use anyhow::{Context as _, ensure};

    use crate::code::Language;
    use crate::sql::Schema;
    use crate::sql::database::Database;
    use crate::values::amount::Amounts;
    use crate::values::rule::Rule;
    use crate::{Values, read_code};

    /// A line of `probes.txt`: a number, or a text as JSON writes it.
    fn probe(line: &str) -> anyhow::Result<Result<String, i128>> {
        let Some(text) = line.strip_prefix('"') else {
            return Ok(Err(line.parse()?));
        };
        let mut units = Vec::new();
        let mut rest = text.strip_suffix('"').context("no end")?;
        while let Some(c) = rest.chars().next() {
            if let Some(code) = rest.strip_prefix("\\u") {
                units.push(u16::from_str_radix(&code[..4], 16)?);
                rest = &code[4..];
            } else if let Some(after) = rest.strip_prefix('\\') {
                units.push(match after.as_bytes()[0] {
                    b'n' => 10,
                    b't' => 9,
                    other => other.into(),
                });
                rest = &after[1..];
            } else {
                units.push(u16::try_from(u32::from(c))?);
                rest = &rest[c.len_utf8()..];
            }
        }
        Ok(Ok(String::from_utf16(&units)?))
    }

    fn accepts(values: &Values, probe: &Result<String, i128>) -> bool {
        match (values, probe) {
            (Values::Text(rule), Ok(text)) => rule.accepts(text),
            (Values::Number(amounts), Err(number)) => amounts.has(*number),
            _ => false,
        }
    }

    #[test]
    fn a_function_that_calls_itself_has_an_end() -> anyhow::Result<()> {
        let code =
            "pub struct Word(String); impl Word { pub fn new(v: String) -> Result<Self, ()> {
            check(&v)?; Ok(Self(v)) } }
            fn check(v: &str) -> Result<(), ()> { if again(v) { return Err(()); } check(v) }
            fn again(v: &str) -> bool { v.is_empty() || again(v) }";
        let mut source = crate::rust::Crate::default();
        source.read(&Arc::from(Path::new("word.rs")), code);
        let ty = source.named("Word").map_err(anyhow::Error::msg)?;
        assert!(
            source
                .values(ty)
                .is_ok_and(|reading| reading.unread.is_some())
        );
        Ok(())
    }

    /// Go, Rust, Java and Node ran these functions, see `run.sh` there.
    #[test]
    fn functions_are_read_as_they_run() -> anyhow::Result<()> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks");
        let read = |name: &str| std::fs::read_to_string(folder.join(name));
        let probes = read("probes.txt")?;
        let probes: Vec<_> = probes.lines().map(probe).collect::<Result<_, _>>()?;
        let mut wrong = Vec::new();
        for (language, file, answers) in [
            (Language::Go, "rules.go", "go.answers"),
            (Language::Rust, "rules.rs", "rust.answers"),
            (Language::Go, "tags.go", "tags.answers"),
            (Language::Java, "Rules.java", "java.answers"),
            (Language::Java, "Checks.java", "checks.java.answers"),
            (Language::Kotlin, "Checks.kt", "checks.kt.answers"),
            (Language::TypeScript, "rows.ts", "rows.answers"),
            (Language::TypeScript, "rules.ts", "typescript.answers"),
        ] {
            let files = [(Arc::from(Path::new(file)), read(file)?)];
            let source = read_code(language, &files);
            ensure!(source.findings.is_empty(), "{:?}", source.findings);
            let answers = read(answers)?;
            ensure!(!answers.is_empty(), "no answers for {file}");
            for line in answers.lines() {
                let (name, answers) = line.split_once(' ').context("no answers")?;
                let ty = source.named(name).map_err(anyhow::Error::msg)?;
                let reading = match source.values(ty) {
                    Err(_) if name.starts_with("Not") => continue,
                    Ok(_) if name.starts_with("Not") => {
                        wrong.push(format!("{file} {name} is judged"));
                        continue;
                    }
                    Ok(reading) => reading,
                    Err(err) => {
                        wrong.push(format!("{file}:{} {name}: {err}", err.place.line));
                        continue;
                    }
                };
                let is_part =
                    name.starts_with("Part") || name.contains(".Part") || name.contains("[\"part");
                if reading.unread.is_some() != is_part {
                    wrong.push(format!("{file} {name}: unread {:?}", reading.unread));
                }
                let is_mine = |probe: &&Result<String, i128>| match &reading.values {
                    Values::Text(_) => probe.is_ok(),
                    _ => probe.is_err(),
                };
                let mine: Vec<_> = probes.iter().filter(is_mine).collect();
                ensure!(mine.len() == answers.len(), "{name} has other probes");
                for (probe, answer) in mine.into_iter().zip(answers.chars()) {
                    let answer = answer == '1';
                    let found = accepts(&reading.values, probe);
                    // What is not read can only refuse more.
                    if found != answer && !(is_part && found) {
                        wrong.push(format!("{file} {name}: {probe:?} is {answer}"));
                    }
                    let is_ascii = probe.as_ref().is_ok_and(|text| text.is_ascii());
                    if let Some(ascii) = reading.ascii.as_ref().filter(|_| is_ascii)
                        && accepts(ascii, probe) != answer
                    {
                        wrong.push(format!("{file} {name}: {probe:?} is {answer} in ASCII"));
                    }
                }
            }
        }
        ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }

    /// PostgreSQL 17, MySQL 8.4, SQLite 3.53, MariaDB 13.1 and CockroachDB 25.4 took these values, see
    /// `run.sh` in `rules`.
    #[test]
    fn sql_rules_are_read_as_the_database_does() -> anyhow::Result<()> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let read = |name: &str| std::fs::read_to_string(folder.join(name));
        let probes = read("checks/probes.txt")?;
        let probes: Vec<_> = probes.lines().map(probe).collect::<Result<_, _>>()?;
        let mut wrong = Vec::new();
        for (database, name) in [
            (Database::Postgres, "postgres"),
            (Database::Mysql, "mysql"),
            (Database::Sqlite, "sqlite"),
            (Database::Mariadb, "mariadb"),
            (Database::Cockroach, "cockroach"),
        ] {
            let (rules, answers) = (
                read(&format!("rules/{name}.txt"))?,
                read(&format!("rules/{name}.answers"))?,
            );
            ensure!(rules.lines().count() == answers.lines().count(), "{name}");
            for (rule, answers) in rules.lines().zip(answers.lines()) {
                let mut schema = Schema {
                    database,
                    ..Schema::default()
                };
                let is_refused = rule.starts_with("! ");
                let ignores_some = rule.starts_with("~ ");
                let column = rule.trim_start_matches(['!', '~', ' ']);
                let path = Arc::from(Path::new("t.sql"));
                schema.read(&path, &format!("CREATE TABLE t (v {column})"));
                let item = schema.items.get("t.v").with_context(|| rule.to_owned())?;
                let values = match schema.values(item) {
                    Ok(_) if is_refused => {
                        wrong.push(format!("{name} {rule}: is judged"));
                        continue;
                    }
                    Err(_) if is_refused => continue,
                    Ok(values) => values,
                    Err(err) => {
                        wrong.push(format!("{name} {rule}: {}", err.what));
                        continue;
                    }
                };
                let is_text = matches!(values, Values::Text(_));
                let mine: Vec<_> = probes.iter().filter(|one| one.is_ok() == is_text).collect();
                ensure!(mine.len() == answers.len(), "{name} {rule}");
                let is_odd = |probe: &Result<String, i128>| {
                    let end = probe.as_ref().ok().and_then(|text| text.chars().last());
                    let has = |c| probe.as_ref().is_ok_and(|text| text.contains(c));
                    end == Some(' ') || has('\u{feff}') || has('\u{7f}')
                };
                let pairs = mine.into_iter().zip(answers.chars());
                let pairs = pairs.filter(|(probe, _)| !ignores_some || !is_odd(probe));
                wrong.extend(
                    pairs
                        .filter(|(probe, answer)| accepts(&values, probe) != (*answer == '1'))
                        .map(|(probe, answer)| format!("{name} {rule}: {probe:?} is {answer}")),
                );
            }
        }
        ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }

    /// The TypeScript compiler lists the values of these types, see `run.sh` there.
    #[test]
    fn values_are_read_as_the_compiler_does() -> anyhow::Result<()> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks");
        let read = |name: &str| std::fs::read_to_string(folder.join(name));
        let files = [(Arc::from(Path::new("values.ts")), read("values.ts")?)];
        let source = read_code(Language::TypeScript, &files);
        ensure!(source.findings.is_empty(), "{:?}", source.findings);
        let mut wrong = Vec::new();
        for line in read("values.answers")?.lines() {
            let (name, wanted) = line.split_once(' ').context("no values")?;
            let ty = source.named(name).map_err(anyhow::Error::msg)?;
            let reading = source.values(ty).ok();
            let found = reading.filter(|reading| reading.unread.is_none());
            let is_list = wanted != "other" && !name.starts_with("Not");
            let Some(found) = found.filter(|_| is_list) else {
                if is_list || source.values(ty).is_ok_and(|one| one.unread.is_none()) {
                    wrong.push(format!("{name} is read: {}", !is_list));
                }
                continue;
            };
            let wanted: Vec<_> = wanted.split(' ').map(probe).collect::<Result<_, _>>()?;
            let numbers = wanted.iter().filter_map(|one| one.as_ref().err());
            let all = match &found.values {
                Values::Number(_) => {
                    Values::Number(Amounts::new(numbers.map(|number| (*number, *number))))
                }
                _ => Values::Text(Rule::listed(wanted.iter().flatten().cloned())),
            };
            let notes = all.differences(&found.values, "the linter");
            if !notes.is_empty() {
                wrong.push(format!("{name}: {notes:?}"));
            }
        }
        ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }
}
