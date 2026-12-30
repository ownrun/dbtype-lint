//! Read the enums and models of a Prisma schema. Prisma makes the TypeScript types from it.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use crate::Values;
use crate::report::Place;
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::stored::{Basic, Native};
use crate::values::amount::Amounts;
use crate::values::rule::Rule;

#[derive(Debug, Default)]
pub struct Prisma {
    /// The name in the schema, and the enum.
    enums: Vec<(String, RustType)>,
    models: Vec<Model>,
}

#[derive(Debug)]
struct Model {
    name: String,
    place: Place,
    table: Option<String>,
    /// With the type in the schema.
    columns: Vec<(Column, String)>,
}

impl Prisma {
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let mut lines = text.lines().enumerate().map(|(at, line)| Line {
            text: without_comment(line),
            path,
            number: at + 1,
        });
        while let Some(head) = lines.next() {
            let words: Vec<_> = head.text.split_whitespace().collect();
            let [kind @ ("enum" | "model"), name, "{", ..] = words[..] else {
                continue;
            };
            let place = head.place(name);
            let body: Vec<_> = lines
                .by_ref()
                .take_while(|line| line.text.trim() != "}")
                .collect();
            let table = body.iter().find_map(|line| option(line.text, "@@map"));
            if kind == "enum" {
                let words = body.iter().filter_map(|line| {
                    let own = line.name()?;
                    Some(option(line.text, "@map").unwrap_or_else(|| own.to_owned()))
                });
                let values = Values::Text(Rule::listed(words));
                let definition = Definition::Given(Ok(Reading::exact(values)));
                // An SQL type has the name in the database.
                let shown = table.unwrap_or_else(|| name.to_owned());
                let ty = RustType::new(shown, place, definition);
                self.enums.push((name.to_owned(), ty));
                continue;
            }
            let columns = body.iter().filter_map(|line| {
                let own = line.name()?;
                let ty = line.text.split_whitespace().nth(1)?;
                let explicit = option(line.text, "@map");
                let column = Column {
                    field: format!("{name}.{own}"),
                    is_explicit: true,
                    name: explicit.unwrap_or_else(|| own.to_owned()),
                    place: line.place(own),
                    holds: Holds::Plain,
                    native: native(ty),
                };
                Some((column, ty.to_owned()))
            });
            self.models.push(Model {
                name: name.to_owned(),
                place,
                table,
                columns: columns.collect(),
            });
        }
    }

    pub fn finish(self) -> Vec<RustType> {
        let models: BTreeSet<_> = self.models.iter().map(|one| one.name.clone()).collect();
        let holds = |ty: &str| {
            let one = ty.trim_end_matches('?');
            Some(match one {
                _ if models.contains(one.trim_end_matches("[]")) => return None,
                "String" | "Int" | "BigInt" | "Bytes" => Holds::Plain,
                "Boolean" => Holds::Bool,
                _ if one.ends_with("[]") => Holds::Unclear("this field holds a list"),
                _ => {
                    let mut found = self.enums.iter().filter(|(name, _)| name == one);
                    match (found.next(), found.next()) {
                        (Some((_, only)), None) => Holds::Named {
                            name: only.name.clone(),
                            package: Some(PRISMA.to_owned()),
                        },
                        _ => Holds::Unclear("the linter does not know the type of this field"),
                    }
                }
            })
        };
        let rows: Vec<_> = self
            .models
            .into_iter()
            .map(|model| {
                let columns = model.columns.into_iter().filter_map(|(column, ty)| {
                    // The field for a row of another table is no column.
                    let holds = holds(&ty)?;
                    Some(Column { holds, ..column })
                });
                let definition = Definition::Row {
                    table: Some(model.table.unwrap_or_else(|| model.name.clone())),
                    columns: columns.collect(),
                    embeds: Vec::new(),
                    covers: Vec::new(),
                };
                RustType::new(model.name, model.place, definition)
            })
            .collect();
        let enums = self.enums.into_iter().map(|(_, ty)| ty);
        enums.chain(rows).collect()
    }
}

fn native(ty: &str) -> Native {
    let inner = ty.trim_end_matches('?');
    let whole = |half: i128| Some(Basic::Whole(Amounts::new([(-half, half - 1)])));
    Native {
        longest: None,
        is_written: false,
        takes_null: (!ty.ends_with("[]") && !ty.starts_with("Unsupported"))
            .then_some(inner.len() < ty.len()),
        basic: match inner {
            "String" => Some(Basic::Text),
            "Int" => whole(1 << 31),
            "BigInt" => whole(1 << 63),
            "Boolean" => Some(Basic::Bool),
            "Bytes" => Some(Basic::Bytes),
            _ => None,
        },
        is_column: true,
    }
}

/// The extension of the files, and the package of a type that comes from one.
pub const PRISMA: &str = "prisma";

pub fn is_prisma(path: &Path) -> bool {
    path.extension().is_some_and(|found| found == PRISMA)
}

struct Line<'a> {
    text: &'a str,
    path: &'a Arc<Path>,
    number: usize,
}

impl Line<'_> {
    /// The first word, if it can be the name of a field or a value.
    fn name(&self) -> Option<&str> {
        let name = self.text.split_whitespace().next()?;
        name.starts_with(char::is_alphabetic).then_some(name)
    }

    fn place(&self, name: &str) -> Place {
        let before = self.text.find(name).map(|at| &self.text[..at]);
        Place {
            path: Arc::clone(self.path),
            line: self.number,
            column: before.unwrap_or_default().chars().count() + 1,
            width: name.chars().count(),
        }
    }
}

fn without_comment(line: &str) -> &str {
    let mut is_text = false;
    let mut is_escaped = false;
    let end = line.char_indices().find(|(at, c)| {
        match c {
            '"' if !is_escaped => is_text = !is_text,
            '/' if !is_text && line[*at..].starts_with("//") => return true,
            _ => {}
        }
        is_escaped = *c == '\\' && !is_escaped;
        false
    });
    end.map_or(line, |(at, _)| &line[..at])
}

/// The text in `@map("state")` or `@map(name: "state")`.
fn option(line: &str, name: &str) -> Option<String> {
    let mut found = line.match_indices(name);
    let (at, _) = found.find(|(at, _)| !line[..*at].ends_with('@'))?;
    let rest = line[at + name.len()..].trim_start().strip_prefix('(')?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("name:").unwrap_or(rest).trim_start();
    let (text, _) = rest.strip_prefix('"')?.split_once('"')?;
    Some(text.to_owned())
}
