//! Findings with the source lines they are about.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// A range in one line of a file. Lines and columns start at 1.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: Arc<Path>,
    pub line: usize,
    pub column: usize,
    pub width: usize,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.path.display(), self.line)
    }
}

/// A part of the source that the linter does not understand. It never guesses.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{what}")]
pub struct Unreadable {
    pub what: String,
    pub place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The rules accept different values.
    Differ,
    /// An SQL type has no Rust type of the same name.
    Missing,
    /// A text column does not say what it holds with a type.
    Unnamed,
    /// The list of known columns names one that needs no type.
    Outdated,
    /// The linter cannot read a rule, so the pair is not checked.
    NotChecked,
    /// It looks wrong, but the linter cannot be sure. This is no reason to fail.
    Maybe,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Differ => "differ",
            Self::Missing => "missing",
            Self::Unnamed => "unnamed",
            Self::Outdated => "outdated",
            Self::NotChecked => "not checked",
            Self::Maybe => "maybe",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: Kind,
    /// The name that turns it off, for SQL in the code.
    pub rule: Option<&'static str>,
    pub title: String,
    pub places: Vec<(Place, String)>,
    pub notes: Vec<String>,
}

/// The most errors of one step that GitHub shows.
const SHOWN: usize = 10;

/// Commands in the output of a GitHub action that show the findings at their lines. A finding can be
/// about a line of SQL and one of the code, and the second one only gets the room that is left.
pub fn github_errors(findings: &[&Finding]) -> Vec<String> {
    let at = |index: usize| {
        let findings = findings.iter();
        findings.filter_map(move |one| one.places.get(index).map(|_| (*one, Some(index))))
    };
    let without = findings.iter().filter(|one| one.places.is_empty());
    let without = without.map(|one| (*one, None));
    let all = without.chain(at(0)).chain(at(1));
    all.take(SHOWN)
        .map(|(one, index)| github_error(one, index))
        .collect()
}

fn github_error(finding: &Finding, index: Option<usize>) -> String {
    let data = |text: &str| {
        let text = text.replace('%', "%25");
        text.replace('\r', "%0D").replace('\n', "%0A")
    };
    let property = |text: &str| data(text).replace(':', "%3A").replace(',', "%2C");
    let mut out = format!(
        "::error title={}",
        property(&format!("dbtype-lint: {}", finding.kind.label()))
    );
    let mut lines = vec![finding.title.clone()];
    for (number, (place, label)) in finding.places.iter().enumerate() {
        if Some(number) != index {
            lines.push(format!("{place}: {label}"));
            continue;
        }
        // GitHub does not know in which folder the linter runs, and does not follow `..`.
        let path = std::path::absolute(&place.path).unwrap_or_else(|_| place.path.to_path_buf());
        let path = path.components().fold(PathBuf::new(), |mut path, part| {
            if part == Component::ParentDir {
                path.pop();
            } else {
                path.push(part);
            }
            path
        });
        let (path, line, column) = (path.display().to_string(), place.line, place.column);
        // Writing to a string cannot fail.
        let _written = write!(out, ",file={},line={line},col={column}", property(&path));
    }
    lines.extend(finding.notes.iter().cloned());
    lines.extend(finding.rule.map(|rule| format!("rule: {rule}")));
    format!("{out}::{}", data(&lines.join("\n")))
}

/// Print findings like a compiler does, with the lines of the files.
pub struct Printer {
    sources: BTreeMap<PathBuf, String>,
    color: bool,
}

impl Printer {
    pub fn new(sources: BTreeMap<PathBuf, String>, color: bool) -> Self {
        Self { sources, color }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn print(&self, finding: &Finding) -> String {
        let color = match finding.kind {
            Kind::Differ | Kind::Missing => "1;31",
            _ => "1;33",
        };
        let label = self.paint(color, finding.kind.label());
        let mut out = format!("{label}: {}\n", self.paint("1", &finding.title));
        finding.places.iter().for_each(|(place, label)| {
            let line = self
                .sources
                .get(&*place.path)
                .and_then(|text| text.lines().nth(place.line - 1))
                .unwrap_or_default();
            let margin = place.line.to_string().len();
            let room = line.chars().count().saturating_sub(place.column - 1).max(1);
            let marks = "^".repeat(place.width.clamp(1, room));
            let arrow = self.paint("34", "-->");
            let bar = self.paint("34", "|");
            // Writing to a string cannot fail.
            let _written = write!(
                out,
                "{:margin$}{arrow} {place}:{}\n{:margin$} {bar}\n{} {bar} {line}\n{:margin$} {bar} {:indent$}{} {label}\n",
                "",
                place.column,
                "",
                place.line,
                "",
                "",
                self.paint("31", &marks),
                indent = place.column - 1,
            );
        });
        let rule = finding.rule.map(|rule| format!("rule: {rule}"));
        finding.notes.iter().chain(&rule).for_each(|note| {
            out.push_str("  = ");
            out.push_str(note);
            out.push('\n');
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(title: &str, lines: &[usize]) -> Finding {
        let place = |line: &usize| Place {
            path: Arc::from(Path::new("/x/../a,b.sql")),
            line: *line,
            column: 3,
            width: 1,
        };
        let places = lines.iter().map(|line| (place(line), "here".to_owned()));
        Finding {
            kind: Kind::Differ,
            rule: None,
            title: title.to_owned(),
            places: places.collect(),
            notes: vec!["100%\n::error::x".to_owned()],
        }
    }

    #[test]
    fn github_gets_each_finding_before_its_second_line() {
        let (one, two, order) = (
            finding("one", &[1, 2]),
            finding("two", &[3]),
            finding("no", &[]),
        );
        let start = "::error title=dbtype-lint%3A differ";
        let notes = "%0A100%25%0A::error::x";
        assert_eq!(
            github_errors(&[&one, &two, &order]),
            [
                format!("{start}::no{notes}"),
                format!("{start},file=/a%2Cb.sql,line=1,col=3::one%0A/x/../a,b.sql:2: here{notes}"),
                format!("{start},file=/a%2Cb.sql,line=3,col=3::two{notes}"),
                format!("{start},file=/a%2Cb.sql,line=2,col=3::one%0A/x/../a,b.sql:1: here{notes}"),
            ]
        );
        assert_eq!(github_errors(&[&one; 11]).len(), SHOWN);
    }
}
