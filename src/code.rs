//! What the readers of the languages other than Rust share.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use tree_sitter::{Language as Grammar, Node, Parser, Range, Tree};

use crate::Values;
use crate::report::{Finding, Kind, Place};
use crate::values::amount::Amounts;
use crate::values::rule::Rule;

/// The language of the types that the database is compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Rust,
    Go,
    TypeScript,
    Java,
    Kotlin,
    Python,
}

impl Language {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::TypeScript => "TypeScript",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Python => "Python",
        }
    }

    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &["rs"],
            Self::Go => &["go"],
            Self::TypeScript => &["ts", "tsx", "mts", "cts", "prisma"],
            // Many projects have both.
            Self::Java | Self::Kotlin => &["java", "kt"],
            Self::Python => &["py"],
        }
    }

    /// Code of others, and tests.
    pub fn skips(self, path: &Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match self {
            Self::Rust => false,
            Self::Go => ["vendor", "testdata"].contains(&&*name) || name.ends_with("_test.go"),
            Self::TypeScript => {
                ["node_modules", "dist", "__tests__"].contains(&&*name)
                    || name.contains(".test.")
                    || name.contains(".spec.")
            }
            Self::Java | Self::Kotlin => {
                let folders = [
                    "test",
                    "tests",
                    "androidTest",
                    "integrationTest",
                    "testFixtures",
                ];
                let ends = [
                    "Test.java",
                    "Tests.java",
                    "IT.java",
                    "Test.kt",
                    "Tests.kt",
                    "IT.kt",
                ];
                folders.contains(&&*name)
                    || name == "target"
                    || ends.iter().any(|end| name.ends_with(end))
            }
            Self::Python => {
                // Alembic has migrations, which are for the tables of their time.
                let others = [
                    "test",
                    "tests",
                    "conftest.py",
                    "venv",
                    ".venv",
                    "site-packages",
                    "node_modules",
                    "alembic",
                ];
                others.contains(&&*name) || name.starts_with("test_") || name.ends_with("_test.py")
            }
        }
    }
}

/// A value in a list of constants.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Literal {
    Text(String),
    Number(i128),
}

/// The values of a list. Nothing if it is empty, or has texts and numbers.
pub fn values_of(all: &BTreeSet<Literal>) -> Option<Values> {
    let texts = all.iter().map(|one| match one {
        Literal::Text(text) => Some(text.clone()),
        Literal::Number(_) => None,
    });
    let numbers = all.iter().map(|one| match one {
        Literal::Number(number) => Some((*number, *number)),
        Literal::Text(_) => None,
    });
    if all.is_empty() {
        return None;
    }
    let texts = texts.collect::<Option<Vec<_>>>().map(Rule::listed);
    let numbers = numbers.collect::<Option<Vec<_>>>().map(Amounts::new);
    texts.map(Values::Text).or(numbers.map(Values::Number))
}

/// A function, or the declaration of a variable. It is read again when all files are known.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub file: File<'a>,
    pub range: Range,
}

/// A file that is being read.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub path: &'a Arc<Path>,
    pub text: &'a str,
}

impl<'a> File<'a> {
    pub fn parse(&self, grammar: &Grammar) -> Option<Tree> {
        let mut parser = Parser::new();
        parser.set_language(grammar).ok()?;
        parser.parse(self.text, None)
    }

    /// Only this part of the file. The places stay the same.
    pub fn parse_part(&self, grammar: &Grammar, part: Range) -> Option<Tree> {
        let mut parser = Parser::new();
        parser.set_language(grammar).ok()?;
        parser.set_included_ranges(&[part]).ok()?;
        parser.parse(self.text, None)
    }

    pub fn typescript(&self) -> Grammar {
        let is_tsx = self.path.extension().is_some_and(|ending| ending == "tsx");
        match is_tsx {
            true => tree_sitter_typescript::LANGUAGE_TSX.into(),
            false => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        }
    }

    pub fn text(&self, node: Node<'_>) -> &'a str {
        self.text.get(node.byte_range()).unwrap_or_default()
    }

    pub fn place(&self, node: Node<'_>) -> Place {
        let (start, end) = (node.start_position(), node.end_position());
        let count = |from: usize, to: usize| {
            let part = self.text.get(from..to);
            part.map_or(to - from, |part| part.chars().count())
        };
        let width = if start.row == end.row {
            count(node.start_byte(), node.end_byte())
        } else {
            usize::from(u16::MAX)
        };
        Place {
            path: Arc::clone(self.path),
            line: start.row + 1,
            column: count(node.start_byte() - start.column, node.start_byte()) + 1,
            width,
        }
    }

    /// A declaration that is not in the grammar.
    pub fn unread(&self, node: Node<'_>, language: Language) -> Finding {
        Finding {
            kind: Kind::NotChecked,
            rule: None,
            title: format!("cannot read this {} code", language.name()),
            places: vec![(self.place(node), "this is not in the grammar".to_owned())],
            notes: Vec::new(),
        }
    }
}

/// The text of a file. Old Python files can be in Latin-1.
pub fn read(path: &Path) -> std::io::Result<String> {
    let is_python = path.extension().is_some_and(|ending| ending == "py");
    match String::from_utf8(std::fs::read(path)?) {
        Err(err) if is_python => Ok(err.into_bytes().into_iter().map(char::from).collect()),
        text => text.map_err(std::io::Error::other),
    }
}

pub fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|child| !child.kind().ends_with("comment"))
        .collect()
}

/// A whole number such as `1_000` or `0x20`.
pub fn whole_number(text: &str) -> Option<i128> {
    let text = text.replace('_', "").to_lowercase();
    let based = [("0x", 16), ("0o", 8), ("0b", 2)]
        .into_iter()
        .find_map(|(start, base)| Some((text.strip_prefix(start)?, base)));
    match based {
        Some((digits, base)) => i128::from_str_radix(digits, base).ok(),
        // `0755` is another number in Go, and an error in TypeScript.
        None if text.starts_with('0') && text != "0" => None,
        None => text.parse().ok(),
    }
}

/// The text of a literal with the escapes that these languages share.
pub fn unescaped(text: &str) -> Option<String> {
    let mut found = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            found.push(c);
            continue;
        }
        found.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            c @ ('\\' | '"' | '\'' | '`') => c,
            _ => return None,
        });
    }
    Some(found)
}
