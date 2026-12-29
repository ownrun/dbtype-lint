//! Compare SQL types with the Rust types of the same name: `space_name` and `SpaceName`. A column
//! with a rule of its own is compared with the type of its field: `users.name` and `User.name`.
//! Reads only source files, both as syntax trees.

pub mod code;
mod compare;
pub mod go;
mod java;
mod known;
mod load;
mod order;
pub mod python;
pub mod queries;
pub mod report;
pub mod rust;
pub mod sql;
mod stored;
pub mod typescript;
pub mod values;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use code::Language;
use compare::{Pairs, plain};
use known::{KnownLine, accept_known, known_lines, unnamed};
use load::{Loaded, files, old_version, read};
use queries::Coverage;
use queries::ignore::Ignores;
use report::{Finding, Kind, Place, Unreadable};
use sql::database::Database;
pub use values::Values;

/// Two types whose values fit, although a part of the Rust type cannot be read.
#[derive(Debug)]
pub struct Partly {
    pub sql: String,
    pub rust: String,
    pub unread: Unreadable,
}

#[derive(Debug)]
pub struct Report {
    /// Pairs of an SQL type and a Rust type with the same rule.
    pub matches: Vec<(String, String)>,
    /// Pairs where SQL accepts all that Rust accepts. If SQL accepts more is not known.
    pub partly: Vec<Partly>,
    pub findings: Vec<Finding>,
    /// How many columns without a type are in the list of known ones.
    pub known: usize,
    /// Rules that no type can hold, with their places. They are not compared.
    pub left_out: Vec<(String, Place)>,
    /// The SQL in the code.
    pub coverage: Coverage,
    /// What has to come first, the migration or the code.
    pub order: Vec<String>,
    pub sources: BTreeMap<PathBuf, String>,
}

/// Compare the types and tables below `sql`, and those that the files below `migrations` leave, with
/// the crates, folders or files in `rust`. The file `known` lists columns that may go without a type, or without a comparison, for now. It can also
/// name the Rust type of a column or of an SQL type: `users.status = Status`. With `since`, also find
/// out if the change since that version in git has a safe order.
pub fn check(
    database: Database,
    sql: &[PathBuf],
    migrations: &[PathBuf],
    language: Language,
    code: &[PathBuf],
    known: Option<&Path>,
    since: Option<&str>,
) -> anyhow::Result<Report> {
    let mut sources = BTreeMap::new();
    let paths = (sql, migrations, code);
    let mut new = read(database, paths, language, &mut |path, extensions, skips| {
        files(path, extensions, skips)?
            .into_iter()
            .map(|path| {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                sources.insert(path.clone(), text.clone());
                Ok((Arc::from(path), text))
            })
            .collect()
    })?;
    // Nothing in a file that takes a migration back is checked, so its comments hide nothing.
    let is_down = |path: &Path| {
        let plain = |path: &Path| path.strip_prefix(".").unwrap_or(path).to_owned();
        let mut folders = migrations.iter().map(|folder| plain(folder));
        folders.any(|folder| plain(path).starts_with(folder))
            // `--sql` reads the file with exactly this path.
            && !sql.iter().any(|one| path.starts_with(one))
            && sql::migrations::is_down(path, |other| sources.contains_key(other))
    };
    let undone: Vec<_> = sources
        .keys()
        .filter(|path| is_down(path))
        .cloned()
        .collect();
    sources.retain(|path, _| !undone.contains(path));
    let order::Version {
        schema,
        source,
        code,
    } = &new;
    let left_out = left_out(schema);
    let mut findings = [&schema.findings[..], &source.findings[..]].concat();
    let mut unnamed = unnamed(schema);
    let mut lines = Vec::new();
    if let Some(path) = known {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        lines = known_lines(path, &text);
        sources.insert(path.to_owned(), text);
    }
    // These columns and types are not known. What their lines find has to be fixed.
    let is_type = |name: &str| schema.items.get(name).is_some_and(|item| item.is_type);
    let (links, kept): (Vec<_>, Vec<_>) = lines.into_iter().partition(|line| {
        line.ty.is_some() && (unnamed.contains_key(&line.column) || is_type(&line.column))
    });
    let mut pairs = compare_all(schema, source, &links, &mut unnamed);
    findings.append(&mut pairs.findings);
    let mut maybes = Vec::new();
    unnamed.retain(|name, finding| {
        if finding.kind != Kind::Unnamed {
            return true;
        }
        let mut guess = pairs.guess(schema, source, name);
        maybes.append(&mut guess.findings);
        // A guess makes no line of the list outdated.
        if guess.matches.is_empty() || kept.iter().any(|line| line.column == *name) {
            return true;
        }
        pairs.matches.append(&mut guess.matches);
        false
    });
    let all = unnamed.len();
    let mut others = stored::findings(schema, source);
    // A line that names the type compares it with the whole column.
    let is_linked = |name: &str| links.iter().any(|line| line.column == name);
    let lengths = stored::lengths(schema, source).into_iter();
    let lengths = lengths.filter(|(name, _)| !is_linked(name));
    maybes.extend(lengths.map(|(_, finding)| finding));
    others.extend(in_sql(schema, &sources, code, &mut maybes));
    let (in_code, coverage) = queries::in_code(schema, language, code, false, &mut maybes);
    // The list of columns without a type does not hide them.
    findings.append(&mut maybes);
    others.extend(in_code);
    let (listed, kept): (Vec<_>, Vec<_>) = kept
        .into_iter()
        .partition(|line| others.iter().any(|(name, _)| *name == line.column));
    others.retain(|(name, _)| listed.iter().all(|line| line.column != *name));
    listed.iter().for_each(|line| {
        unnamed.remove(&line.column);
    });
    findings.extend(others.into_iter().map(|(_, finding)| finding));
    findings.extend(accept_known(&mut unnamed, kept));
    let known = all - unnamed.len();
    findings.extend(unnamed.into_values());
    findings.extend(refused_defaults(schema));
    let mut order = Vec::new();
    if let Some(since) = since {
        let mut old = old_version(database, paths, language, since)?;
        old.for_order();
        new.for_order();
        let (lines, finding) = order::order(&old, &new, &links, since);
        order = lines;
        findings.extend(finding);
    }
    findings.sort_by_key(|finding| finding.kind);
    Ok(Report {
        matches: pairs.matches,
        partly: pairs.partly,
        findings,
        known,
        left_out,
        coverage,
        order,
        sources,
    })
}

/// Compare all types and columns. Those that are compared are not in `unnamed` anymore.
fn compare_all(
    schema: &sql::Schema,
    source: &rust::Crate,
    links: &[KnownLine],
    unnamed: &mut BTreeMap<String, Finding>,
) -> Pairs {
    let mut pairs = Pairs {
        code: source.language.name(),
        ..Pairs::default()
    };
    schema
        .items
        .iter()
        .filter(|(name, item)| item.is_type && links.iter().all(|line| line.column != **name))
        .for_each(|(name, item)| pairs.compare(schema, source, name, item));
    links
        .iter()
        .for_each(|line| pairs.compare_link(schema, source, line));
    links.iter().for_each(|line| {
        unnamed.remove(&line.column);
    });
    *unnamed = std::mem::take(unnamed)
        .into_iter()
        .filter_map(|(name, finding)| {
            let finding = pairs.compare_column(schema, source, &name, finding)?;
            Some((name, finding))
        })
        .collect();
    pairs
}

/// Mistakes in the SQL files alone, without those that a comment there ignores.
fn in_sql(
    schema: &sql::Schema,
    sources: &BTreeMap<PathBuf, String>,
    code: &[Loaded],
    maybes: &mut Vec<Finding>,
) -> Vec<(String, Finding)> {
    let mut found = Vec::new();
    let mut in_schema = queries::in_schema(schema);
    for (path, text) in sources {
        if code.iter().any(|(one, _)| **one == **path) {
            continue;
        }
        let ignores = Ignores::new(&Arc::from(path.as_path()), text);
        maybes.retain(|one| !ignores.hides(path, one));
        in_schema.retain(|(_, one)| {
            let place = one.places.first().map(|(place, _)| place);
            let line = place.filter(|place| *place.path == **path);
            let line = line.map_or(0, |place| place.line);
            !one.rule.is_some_and(|rule| ignores.has(rule, [line; 2]))
        });
        found.extend(ignores.unused().map(|one| (String::new(), one)));
    }
    found.extend(in_schema);
    found
}

/// Defaults that break the rule of their column or type. PostgreSQL only fails when a row needs one.
fn refused_defaults(schema: &sql::Schema) -> Vec<Finding> {
    schema
        .items
        .iter()
        .filter_map(|(name, item)| {
            let place = schema.refused_default(item)?;
            Some(Finding {
                kind: Kind::Differ,
                rule: None,
                title: format!("the default of {name} breaks its own rule"),
                places: vec![(place.clone(), "the rule refuses this value".to_owned())],
                notes: Vec::new(),
            })
        })
        .collect()
}

/// Rules over several columns, and rules about values that cannot be compared, such as dates.
fn left_out(schema: &sql::Schema) -> Vec<(String, Place)> {
    let other = schema
        .items
        .iter()
        .filter(|(_, item)| item.is_array || !schema.is_known(item))
        .flat_map(|(name, item)| {
            let what = if item.is_array {
                "a list"
            } else {
                "this kind of value"
            };
            let rules = item.checks.iter();
            rules.map(move |(_, place)| (format!("{name}: a rule about {what}"), place.clone()))
        });
    let without_type = schema.items.iter().filter_map(|(name, item)| {
        let what = match schema.unknown_type(item) {
            Some(ty) => format!("{name}: no single type {ty} is in these files"),
            None if is_plain_list(schema, item) => format!("{name}: a list of any texts"),
            None => return None,
        };
        Some((what, item.place.clone()))
    });
    schema
        .left_out
        .iter()
        .cloned()
        .chain(other)
        .chain(without_type)
        .collect()
}

/// A `text[]` column. PostgreSQL has no operators for a list of a type and a list of texts, so such
/// a column can have good reasons to go without a type.
fn is_plain_list(schema: &sql::Schema, item: &sql::Item) -> bool {
    item.is_array
        && !item.is_type
        && item.checks.is_empty()
        && schema.is_text(item)
        && schema.base(item).is_none()
}
