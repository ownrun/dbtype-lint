//! What a function lets through that checks a value.

mod pattern;
mod test;

use std::cell::Cell;
use std::collections::BTreeSet;

use crate::Values;
use crate::code::{Literal, values_of};
use crate::report::{Place, Unreadable};
use crate::rust::Reading;
use crate::values::rule::Rule;

pub use pattern::class;
pub use test::{Test, compared_with, trimmed_length, turned};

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

/// The cases of a `switch`, one after the other, so the last one has the rest inside.
pub fn cases(all: Vec<(Test, Vec<Step>)>, rest: Vec<Step>) -> Vec<Step> {
    let all = all.into_iter().rev();
    all.fold(rest, |rest, (test, body)| vec![Step::If(test, body, rest)])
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

/// The steps that are left, and those behind the `if` around them. A copy of them for each way through
/// a long function takes all the memory.
#[derive(Clone, Copy)]
struct Steps<'a> {
    own: &'a [Step],
    then: Option<&'a Steps<'a>>,
}

impl<'a> Steps<'a> {
    fn split_first(self) -> Option<(&'a Step, Self)> {
        match self.own.split_first() {
            Some((step, own)) => Some((step, Self { own, ..self })),
            None => self.then?.split_first(),
        }
    }
}

/// `has_tests` tells whether something has been asked about the value already.
fn outcome(
    steps: Steps<'_>,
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
            let next = |own: &[Step]| {
                let then = Some(&rest);
                outcome(Steps { own, then }, true, (left, place))
            };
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
    let own = &answered(steps)[..];
    let found = outcome(Steps { own, then: None }, false, (&Cell::new(1000), place))?;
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
    let all = Steps {
        own: steps,
        then: None,
    };
    let found = outcome(all, false, (&Cell::new(1000), place))?;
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
        one.values.kind() != base.kind() || base.beyond_missing(&one.values) != Ok(None)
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use anyhow::{Context as _, ensure};

    use crate::Values;
    use crate::code::Language;
    use crate::load::read_code;
    use crate::sql::Schema;
    use crate::sql::database::Database;
    use crate::values::amount::Amounts;
    use crate::values::rule::Rule;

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
            if notes != Ok(Vec::new()) {
                wrong.push(format!("{name}: {notes:?}"));
            }
        }
        ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
        Ok(())
    }
}
