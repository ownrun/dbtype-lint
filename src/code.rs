//! What the readers of the languages share. Most of it is for all but Rust.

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

impl Literal {
    pub fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            Self::Number(_) => None,
        }
    }

    pub const fn number(&self) -> Option<i128> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Text(_) => None,
        }
    }
}

/// The values of a list. Nothing if it is empty, or has texts and numbers.
pub fn values_of(all: &BTreeSet<Literal>) -> Option<Values> {
    let texts = all.iter().map(|one| one.clone().text());
    let numbers = all.iter().map(|one| Some((one.number()?, one.number()?)));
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

impl Source<'_> {
    /// Only this part of the file. The places stay the same.
    pub fn parse(&self, grammar: &Grammar) -> Option<Tree> {
        let mut parser = Parser::new();
        parser.set_language(grammar).ok()?;
        parser.set_included_ranges(&[self.range]).ok()?;
        parser.parse(self.file.text, None)
    }

    pub fn parse_typescript(&self) -> Option<Tree> {
        self.parse(&self.file.typescript())
    }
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

/// The text of a file.
pub fn read(path: &Path) -> std::io::Result<String> {
    decoded(path, std::fs::read(path)?).map_err(std::io::Error::other)
}

/// Some tools of Windows write UTF-16, with a mark at the start.
fn wide(bytes: &[u8]) -> Option<String> {
    let of = match bytes.get(..2)? {
        [0xff, 0xfe] => u16::from_le_bytes,
        [0xfe, 0xff] => u16::from_be_bytes,
        _ => return None,
    };
    let (pairs, []) = bytes[2..].as_chunks::<2>() else {
        return None;
    };
    let units: Vec<_> = pairs.iter().map(|pair| of(*pair)).collect();
    String::from_utf16(&units).ok()
}

/// Python files say at their start if they are not in UTF-8. Of the others, only Latin-1 is known.
pub fn decoded(path: &Path, bytes: Vec<u8>) -> Result<String, std::string::FromUtf8Error> {
    let is_python = path.extension().is_some_and(|ending| ending == "py");
    if let Some(text) = wide(&bytes) {
        return Ok(text);
    }
    match String::from_utf8(bytes) {
        Err(err) if is_python => {
            let text = String::from_utf8_lossy(err.as_bytes());
            let mut start = text.lines().take(2).map(str::to_lowercase);
            let is_latin = start.any(|line| {
                let name = line.split_once("coding").map_or("", |(_, name)| name);
                let name = name.trim_start_matches([':', '=', ' ']).replace('_', "-");
                let name = name.split([' ', ';']).next().unwrap_or_default();
                ["latin-1", "latin1", "iso-8859-1", "iso8859-1"].contains(&name)
            });
            Ok(match is_latin {
                true => err.as_bytes().iter().copied().map(char::from).collect(),
                false => text.into_owned(),
            })
        }
        text => text,
    }
}

pub fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|child| !child.kind().ends_with("comment"))
        .collect()
}

/// Whether one of these words or signs is directly in it: `+` in `a + b`.
pub fn has_token(node: Node<'_>, kinds: &[&str]) -> bool {
    node.children(&mut node.walk())
        .any(|part| kinds.contains(&part.kind()))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A guess would give texts that nobody wrote.
    #[test]
    fn python_says_its_encoding() -> anyhow::Result<()> {
        let read = |name: &str, start: &str| {
            let bytes = [start.as_bytes(), b"KIND = '\xe9'"].concat();
            decoded(Path::new(name), bytes)
        };
        let latin = read("a.py", "#!/bin/python\n# -*- coding: latin-1 -*-\n")?;
        assert!(latin.ends_with("KIND = 'é'"), "{latin}");
        for start in ["# coding=cp1251\n", ""] {
            let other = read("a.py", start)?;
            assert!(other.ends_with("KIND = '\u{fffd}'"), "{other}");
        }
        assert!(read("a.go", "").is_err());
        Ok(())
    }

    #[test]
    fn a_mark_at_the_start_says_utf_16() -> anyhow::Result<()> {
        let sql = "SELECT 'é';";
        let units = || [0xfeff].into_iter().chain(sql.encode_utf16());
        let little: Vec<_> = units().flat_map(u16::to_le_bytes).collect();
        let big: Vec<_> = units().flat_map(u16::to_be_bytes).collect();
        for bytes in [&little, &big] {
            assert_eq!(decoded(Path::new("a.sql"), bytes.clone())?, sql);
        }
        let cut = little[..little.len() - 1].to_vec();
        assert!(decoded(Path::new("a.sql"), cut).is_err());
        Ok(())
    }
}
