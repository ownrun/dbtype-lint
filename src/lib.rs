//! Compare SQL types with the Rust types of the same name: `space_name` and `SpaceName`. A column
//! with a rule of its own is compared with the type of its field: `users.name` and `User.name`.
//! Reads only source files, both as syntax trees.

pub mod amount;
mod broken;
pub mod bytes;
mod checks;
mod class_validator;
pub mod code;
pub mod database;
mod dropped;
mod filled;
pub mod go;
mod go_checks;
pub mod ignore;
mod java;
mod java_checks;
pub mod migrations;
mod order;
pub mod pattern;
pub mod prisma;
pub mod queries;
pub mod report;
pub mod rule;
pub mod rust;
pub mod sql;
mod stored;
pub mod typescript;
mod typescript_checks;
mod unique;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use amount::Amounts;
use anyhow::Context as _;
use bytes::Bytes;
use code::Language;
use database::Database;
use ignore::Ignores;
use prisma::{Prisma, is_prisma};
use queries::Coverage;
use report::{Finding, Kind, Place, Unreadable};
use rule::Rule;
use rust::{Field, Held};

/// Which values a type accepts.
#[derive(Debug, Clone)]
pub enum Values {
    Text(Rule),
    Number(Amounts),
    Bytes(Bytes),
}

impl Values {
    fn without_capitals(&self) -> Self {
        match self {
            Self::Text(rule) => Self::Text(rule.without_capitals()),
            other => other.clone(),
        }
    }

    /// Every ASCII text. In those, each character is one byte.
    fn ascii() -> Self {
        Self::Text(Rule::every(rule::Set::new([(0, 0x7f)])))
    }

    const fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "a text",
            Self::Number(_) => "a number",
            Self::Bytes(_) => "bytes",
        }
    }

    /// Every value of this kind.
    fn all(&self) -> Self {
        match self {
            Self::Text(_) => Self::Text(Rule::any()),
            Self::Number(_) => Self::Number(Amounts::from(i128::MIN)),
            Self::Bytes(_) => Self::Bytes(Bytes::any()),
        }
    }

    /// No value of this kind.
    fn none(&self) -> Self {
        let none = Amounts::new([]);
        match self {
            Self::Text(_) => Self::Text(Rule::listed([])),
            Self::Number(_) => Self::Number(none),
            Self::Bytes(_) => Self::Bytes(Bytes::length(&none)),
        }
    }

    /// Whether these are single values, and not a range or a pattern.
    fn is_short_list(&self) -> bool {
        const MOST: i128 = 64;
        match self {
            Self::Text(rule) => rule.is_list(),
            Self::Number(amounts) => {
                let mut count = 0_i128;
                amounts.ranges().all(|(from, to)| {
                    count = count.saturating_add(to.saturating_sub(from));
                    count < MOST
                })
            }
            Self::Bytes(_) => false,
        }
    }

    fn is_limited(&self) -> bool {
        self.beyond_missing(&self.all()).is_some()
    }

    /// Both have to be of the same kind.
    fn and(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => Self::Text(a.and(b)),
            (Self::Number(a), Self::Number(b)) => Self::Number(a.and(b)),
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(a.and(b)),
            _ => self.clone(),
        }
    }

    fn or(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => Self::Text(a.or(b)),
            (Self::Number(a), Self::Number(b)) => Self::Number(a.or(b)),
            (Self::Bytes(a), Self::Bytes(b)) => Self::Bytes(a.or(b)),
            _ => self.all(),
        }
    }

    /// A value that the other accepts and this one does not, in words.
    fn beyond_missing(&self, other: &Self) -> Option<String> {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => rule::beyond(b, a).map(|text| rule::quoted(&text)),
            (Self::Number(a), Self::Number(b)) => b.beyond(a).map(|number| number.to_string()),
            (Self::Bytes(a), Self::Bytes(b)) => b.beyond(a),
            _ => Some(other.kind().to_owned()),
        }
    }

    /// Every difference in words. Empty if both accept the same values.
    fn differences(&self, rust: &Self, code: &str) -> Vec<String> {
        match (self, rust) {
            (Self::Text(sql), Self::Text(rust)) => rule::differences(sql, rust, code),
            (Self::Number(sql), Self::Number(rust)) => {
                amount::differences("numbers", sql, rust, code)
            }
            (Self::Bytes(sql), Self::Bytes(rust)) => bytes::differences(sql, rust, code),
            _ => vec![format!(
                "SQL holds {}, {code} holds {}",
                self.kind(),
                rust.kind()
            )],
        }
    }
}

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

/// A file and its text.
type Loaded = (Arc<Path>, String);

/// Read the files below each path that have the extension. Skip the SQL tests.
fn files(
    path: &Path,
    extensions: &[&str],
    skips: fn(&Path) -> bool,
) -> anyhow::Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(vec![path.to_owned()]);
    }
    let entries = std::fs::read_dir(path).with_context(|| format!("reading {}", path.display()))?;
    let mut paths = entries
        .map(|entry| Ok(entry?.path()))
        .collect::<anyhow::Result<Vec<_>>>()?;
    paths.sort_unstable();
    let nested: Vec<Vec<PathBuf>> = paths
        .into_iter()
        .filter(|path| {
            let extension = path.extension().and_then(|found| found.to_str());
            let is_file = extension.is_some_and(|found| extensions.contains(&found));
            !skips(path) && (is_file || (path.is_dir() && path.extension().is_none()))
        })
        .map(|path| files(&path, extensions, skips))
        .collect::<anyhow::Result<_>>()?;
    Ok(nested.concat())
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
    let new = read(database, paths, language, &mut |path, extensions, skips| {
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
    let order::Version {
        schema,
        source,
        code,
    } = &new;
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
    let mut pairs = Pairs {
        code: language.name(),
        ..Pairs::default()
    };
    schema
        .items
        .iter()
        .filter(|(name, item)| item.is_type && links.iter().all(|line| line.column != **name))
        .for_each(|(name, item)| pairs.compare(schema, source, name, item));
    findings.append(&mut pairs.findings);
    links
        .iter()
        .for_each(|line| pairs.compare_link(schema, source, line));
    links.iter().for_each(|line| {
        unnamed.remove(&line.column);
    });
    unnamed = unnamed
        .into_iter()
        .filter_map(|(name, finding)| {
            let finding = pairs.compare_column(schema, source, &name, finding)?;
            Some((name, finding))
        })
        .collect();
    findings.append(&mut pairs.findings);
    let all = unnamed.len();
    let mut others = stored::findings(schema, source);
    let mut in_schema = queries::in_schema(schema);
    for (path, text) in &sources {
        if code.iter().any(|(one, _)| **one == **path) {
            continue;
        }
        let ignores = Ignores::new(&Arc::from(path.as_path()), text);
        in_schema.retain(|(_, one)| {
            let place = one.places.first().map(|(place, _)| place);
            let line = place.filter(|place| *place.path == **path);
            let line = line.map_or(0, |place| place.line);
            !one.rule.is_some_and(|rule| ignores.has(rule, [line; 2]))
        });
        others.extend(ignores.unused().map(|one| (String::new(), one)));
    }
    others.extend(in_schema);
    let (in_code, coverage) = queries::in_code(schema, language, code, false);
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
        let old = old_version(database, paths, language, since)?;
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
        left_out: left_out(schema),
        coverage,
        order,
        sources,
    })
}

type Skips = fn(&Path) -> bool;
type Load<'a> = dyn FnMut(&Path, &[&str], Skips) -> anyhow::Result<Vec<Loaded>> + 'a;

/// Read the schema and the code. `load` gives the files below a path that have an extension.
fn read(
    database: Database,
    (sql, migrations, code): (&[PathBuf], &[PathBuf], &[PathBuf]),
    language: Language,
    load: &mut Load<'_>,
) -> anyhow::Result<order::Version> {
    let mut schema = sql::Schema {
        database,
        ..sql::Schema::default()
    };
    for path in sql {
        let found = load(path, &["sql"], |_| false)?;
        found
            .iter()
            .for_each(|(path, text)| schema.read(path, text));
    }
    schema.is_followed = !migrations.is_empty();
    let mut followed = migrations::Migrations::new(database);
    for path in migrations {
        let mut found = load(path, &["sql"], |_| false)?;
        found.retain(|(path, _)| !migrations::is_down(path));
        found.sort_by_cached_key(|(path, _)| migrations::order(path));
        found
            .iter()
            .for_each(|(path, text)| followed.read(path, text));
    }
    followed.finish(&mut schema);

    let skips: Skips = match language {
        Language::Rust => |path| Language::Rust.skips(path),
        Language::Go => |path| Language::Go.skips(path),
        Language::TypeScript => |path| Language::TypeScript.skips(path),
        Language::Java | Language::Kotlin => |path| Language::Java.skips(path),
    };
    let mut all = Vec::new();
    for path in code {
        let source = path.join("src");
        let is_crate = language == Language::Rust && source.is_dir();
        let path = if is_crate { &source } else { path };
        all.extend(load(path, language.extensions(), skips)?);
    }
    schema.dropped.retain_named(&all);
    if !schema.dropped.tables.is_empty() {
        let near = migrations.iter().map(|path| match path.parent() {
            Some(above) if !above.as_os_str().is_empty() => above,
            _ if path == Path::new(".") => Path::new(".."),
            _ => Path::new("."),
        });
        let is_far: Skips = |path| {
            let name = path.file_name().unwrap_or_default();
            ["node_modules", "target", "vendor", ".git"]
                .iter()
                .any(|one| name == *one)
        };
        let near: BTreeSet<_> = near.chain(code.iter().map(PathBuf::as_path)).collect();
        let others: anyhow::Result<Vec<_>> = near
            .into_iter()
            .map(|path| load(path, &["sql"], is_far))
            .collect();
        match others {
            Ok(others) => {
                let plain = |path: &Path| path.strip_prefix(".").unwrap_or(path).to_owned();
                // From inside the folder, its files start with `../` here. That is no problem, as
                // the folder drops the table too.
                let own: Vec<_> = migrations.iter().map(|path| plain(path)).collect();
                let is_own = |path: &Path| {
                    let mut own = own.iter().filter(|own| !own.as_os_str().is_empty());
                    migrations::is_down(path) || own.any(|own| plain(path).starts_with(own))
                };
                let others = others.into_iter().flatten();
                let others = others.filter(|(path, _)| !is_own(path)).collect();
                schema.dropped.forget_made(&others);
            }
            // Without these files, nobody can tell.
            Err(_) => schema.dropped.tables.clear(),
        }
    }
    Ok(order::Version {
        source: read_code(language, &all),
        schema,
        code: all,
    })
}

/// The same files in an earlier version.
fn old_version(
    database: Database,
    paths: (&[PathBuf], &[PathBuf], &[PathBuf]),
    language: Language,
    since: &str,
) -> anyhow::Result<order::Version> {
    let read = read(database, paths, language, &mut |path, extensions, skips| {
        let all = order::old_files(since, &[path.to_owned()], extensions)?;
        let all = all.into_iter().filter(|(own, _)| {
            // The same files as `files` finds.
            let below = own.strip_prefix(path).unwrap_or(own);
            let folders = below.parent().unwrap_or(below);
            let is_plain = folders
                .iter()
                .all(|one| Path::new(one).extension().is_none());
            is_plain && !below.iter().any(|one| skips(Path::new(one)))
        });
        Ok(all.map(|(path, text)| (Arc::from(path), text)).collect())
    })?;
    let is_empty = read.schema.items.is_empty() || read.code.is_empty();
    anyhow::ensure!(
        !is_empty,
        "{since} has no tables or no code in these folders"
    );
    Ok(read)
}

fn read_code(language: Language, files: &[(Arc<Path>, String)]) -> rust::Crate {
    let mut source = rust::Crate::default();
    source.language = language;
    source.replaced = files.iter().flat_map(|(_, text)| replaced(text)).collect();
    let files = files.iter();
    match language {
        Language::Rust => {
            files.for_each(|(path, text)| source.read(path, text));
            source.expand_macros();
        }
        Language::Go => {
            let mut go = go::Go::default();
            files.for_each(|(path, text)| go.read(path, text));
            (source.types, source.findings) = go.finish();
        }
        Language::TypeScript => {
            let mut typescript = typescript::TypeScript::default();
            let mut prisma = Prisma::default();
            files.for_each(|(path, text)| match is_prisma(path) {
                true => prisma.read(path, text),
                false => typescript.read(path, text),
            });
            (source.types, source.findings) = typescript.finish();
            source.types.extend(prisma.finish());
        }
        Language::Java | Language::Kotlin => {
            let mut java = java::Java::default();
            files.for_each(|(path, text)| java.read(path, text));
            (source.types, source.findings) = java.finish();
        }
    }
    source
}

/// The columns that a query in this code gives another value if they are NULL.
fn replaced(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let calls = ["coalesce(", "ifnull("];
    let found = calls.iter().flat_map(|call| text.split(call).skip(1));
    let names = found.filter_map(|rest| {
        let argument = rest.split([',', ')']).next()?;
        let name = argument.rsplit('.').next()?;
        Some(
            name.trim_matches([' ', '`', '"', '\\', '\n', '\t'])
                .to_owned(),
        )
    });
    names.collect()
}

/// The name without schema, separators and capitals. `context.space_name` and `SpaceName` are equal.
fn plain(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The usual Rust name for an SQL type, for messages.
fn rust_name(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or(name);
    last.split('_')
        .flat_map(|word| {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(chars)
        })
        .collect()
}

fn not_checked(title: String, err: Unreadable) -> Finding {
    Finding {
        kind: Kind::NotChecked,
        rule: None,
        title,
        places: vec![(err.place, err.what)],
        notes: Vec::new(),
    }
}

#[derive(Debug, Default)]
struct Pairs {
    /// The name of the language.
    code: &'static str,
    matches: Vec<(String, String)>,
    partly: Vec<Partly>,
    findings: Vec<Finding>,
}

impl Pairs {
    /// Compare one SQL type with all Rust types of the same name.
    fn compare(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        name: &str,
        item: &sql::Item,
    ) {
        let partners: Vec<_> = source
            .types
            .iter()
            .filter(|ty| !ty.is_row() && ty.is_called(name))
            .collect();
        if partners.is_empty() && !schema.is_known(item) {
            return;
        }
        let sql_values = match schema.values(item) {
            Ok(values) => values,
            Err(err) => {
                let title = format!("cannot read the rule of the SQL type {name}");
                return self.findings.push(not_checked(title, err));
            }
        };
        if partners.is_empty() {
            self.findings
                .extend(missing(schema, name, item, &sql_values, self.code));
        }
        partners.into_iter().for_each(|ty| {
            let title = format!("cannot read the rule of the {} type {}", self.code, ty.name);
            match source.values_beside(ty, &sql_values) {
                // `type Method int` with a `String()` is never read from a text by itself.
                Ok(rust::Reading {
                    values: Values::Number(_),
                    ..
                }) if self.code == "Go" && matches!(sql_values, Values::Text(_)) => {
                    let what = "SQL holds a text, and code must turn this number into it";
                    let err = Unreadable {
                        what: what.to_owned(),
                        place: ty.place.clone(),
                    };
                    self.findings.push(not_checked(title, err));
                }
                Ok(reading) => {
                    let reading = without_line_end(schema, item, reading, self.code);
                    self.compare_pair((name, item), &sql_values, ty, reading);
                }
                Err(err) => self.findings.push(not_checked(title, err)),
            }
        });
    }

    fn compare_pair(
        &mut self,
        (name, item): (&str, &sql::Item),
        sql_values: &Values,
        ty: &rust::RustType,
        reading: rust::Reading,
    ) {
        let label = label(item);
        let differ = |notes: Vec<String>| Finding {
            kind: Kind::Differ,
            rule: None,
            title: format!("{name} and {} accept different values", ty.name),
            places: vec![
                (item.place.clone(), label.to_owned()),
                (ty.place.clone(), format!("the {} type", self.code)),
            ],
            notes,
        };
        // Go accepts other values too, so only its constants can be wrong.
        if ty.is_open() && !sql_values.is_short_list() {
            let Some(example) = sql_values.beyond_missing(&reading.values) else {
                return self.partly.push(Partly {
                    sql: name.to_owned(),
                    rust: ty.name.clone(),
                    unread: Unreadable {
                        what: "code can make other values than the constants".to_owned(),
                        place: ty.place.clone(),
                    },
                });
            };
            let note = format!("example: only {} accepts {example}", self.code);
            return self.findings.push(differ(vec![note]));
        }
        // Types keep the older answer, which is only that they are not checked.
        let ascii = reading.ascii.filter(|_| !item.is_type);
        let is_same_in_ascii = ascii.is_some();
        if let Some(rust) = ascii {
            let mut notes = sql_values
                .and(&Values::ascii())
                .differences(&rust, self.code);
            if !notes.is_empty() {
                let what = match self.code {
                    "TypeScript" | "Java" | "Kotlin" => "an emoji twice",
                    _ => "bytes",
                };
                let code = self.code;
                notes.push(format!(
                    "{code} counts {what}, so this is only about ASCII texts"
                ));
                return self.findings.push(differ(notes));
            }
        }
        if let Some(unread) = reading.unread {
            let Some(example) = sql_values.beyond_missing(&reading.values) else {
                return self.partly.push(Partly {
                    sql: name.to_owned(),
                    rust: ty.name.clone(),
                    unread,
                });
            };
            let title = format!("cannot read the rule of the {} type {}", self.code, ty.name);
            let mut finding = not_checked(title, unread);
            finding.places.push((item.place.clone(), label.to_owned()));
            finding.notes.push(match is_same_in_ascii {
                true => "both accept the same ASCII texts".to_owned(),
                false => format!(
                    "SQL refuses {example}, and no step that can be read refuses it in {}",
                    self.code
                ),
            });
            return self.findings.push(finding);
        }
        let notes = sql_values.differences(&reading.values, self.code);
        if notes.is_empty() {
            return self.matches.push((name.to_owned(), ty.name.clone()));
        }
        self.findings.push(differ(notes));
    }

    /// Compare a column that has a rule of its own with the type of the field that holds it. The
    /// result is what is left to say about the column if there is nothing to compare.
    fn compare_column(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        name: &str,
        unnamed: Finding,
    ) -> Option<Finding> {
        let item = schema.items.get(name)?;
        let (table, column) = name.rsplit_once('.')?;
        let fields = source.fields(table, column);
        let Some(first) = fields.first().filter(|_| item.has_rule()) else {
            return Some(unnamed);
        };
        let places = || {
            let labels = fields.iter().map(|field| match field.held {
                Held::Type(ty) => format!("{} holds {}", field.name, ty.name),
                Held::Plain => format!("{} has a type without a rule", field.name),
                Held::Bool => format!("{} is a bool", field.name),
                Held::Unclear(why) => why.to_owned(),
            });
            fields.iter().map(|field| field.place.clone()).zip(labels)
        };
        let refuse = |why: &str| Some(refused(name, item, why, places().collect()));
        let is_same = |field: &Field<'_>| match (field.held, first.held) {
            (Held::Type(one), Held::Type(other)) => std::ptr::eq(one, other),
            (Held::Plain, Held::Plain) | (Held::Bool, Held::Bool) => true,
            _ => false,
        };
        if fields.len() > 1 && !fields.iter().all(is_same) {
            return refuse("several structs could hold it, and they do not agree");
        }
        let ty = match first.held {
            Held::Type(ty) => ty,
            // MySQL and SQLite store a bool as 0 or 1.
            Held::Bool
                if !schema.database.is_postgres()
                    && matches!(schema.values(item), Ok(Values::Number(amounts))
                        if amounts == Amounts::new([(0, 1)])) =>
            {
                self.matches.push((name.to_owned(), "bool".to_owned()));
                return None;
            }
            Held::Unclear(_) | Held::Bool => return refuse("the type of its field is unclear"),
            Held::Plain => {
                return Some(Finding {
                    places: unnamed.places.into_iter().chain(places()).collect(),
                    ..unnamed
                });
            }
        };
        // Such as `old.users` next to `app.users`.
        let is_shared = schema.items.keys().any(|other| {
            other.rsplit_once('.').is_some_and(|(other, name)| {
                let others = || source.fields(other, column);
                name == column
                    && other != table
                    && (!first.names_table || plain(other) == plain(table))
                    && others().iter().any(|other| other.place == first.place)
            })
        });
        if is_shared {
            return refuse("its struct could belong to several tables");
        }
        self.compare_held(schema, source, (name, item), ty, places().collect())
    }

    /// Compare a column or an SQL type with the Rust type that its line in the list names.
    fn compare_link(&mut self, schema: &sql::Schema, source: &rust::Crate, line: &KnownLine) {
        let name = &line.column;
        let (Some(item), Some(ty)) = (schema.items.get(name), &line.ty) else {
            return;
        };
        let places = vec![(line.place.clone(), "this line names the type".to_owned())];
        let finding = match source.named(ty) {
            Ok(ty) => self.compare_held(schema, source, (name, item), ty, places),
            Err(why) => Some(refused(name, item, &why, places)),
        };
        self.findings.extend(finding);
    }

    /// Compare a column with the type that holds it. The places show why it is this type. The result
    /// is why they cannot be compared.
    fn compare_held(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        (name, item): (&str, &sql::Item),
        ty: &rust::RustType,
        places: Vec<(Place, String)>,
    ) -> Option<Finding> {
        let mut sql_values = match schema.values(item) {
            Ok(values) => values,
            Err(err) => {
                let title = format!("cannot compare {name}: cannot read its rule");
                return Some(not_checked(title, err));
            }
        };
        let unread = format!("cannot compare {name}: cannot read the rule of {}", ty.name);
        let mut reading = match source.values_beside(ty, &sql_values) {
            Ok(reading) => reading,
            Err(err) => {
                let mut finding = not_checked(unread, err);
                finding
                    .places
                    .push((item.place.clone(), label(item).to_owned()));
                finding.places.extend(places);
                return Some(finding);
            }
        };
        if sql_values.kind() != reading.values.kind() {
            // Other code turns one into the other.
            let why = sql_values
                .differences(&reading.values, self.code)
                .join(", ");
            return Some(refused(name, item, &why, places));
        }
        if item.collation.ignores_capitals
            && !sql_values
                .differences(&reading.values, self.code)
                .is_empty()
        {
            sql_values = sql_values.without_capitals();
            reading.values = reading.values.without_capitals();
            if reading.unread.is_none()
                && sql_values
                    .differences(&reading.values, self.code)
                    .is_empty()
            {
                let why = "only the capitals differ, and the database ignores them";
                return Some(refused(name, item, why, places));
            }
        }
        let mut own = Self {
            code: self.code,
            ..Self::default()
        };
        let reading = without_line_end(schema, item, reading, self.code);
        own.compare_pair((name, item), &sql_values, ty, reading);
        own.findings
            .iter_mut()
            .for_each(|finding| finding.places.extend(places.iter().cloned()));
        self.matches.append(&mut own.matches);
        self.partly.append(&mut own.partly);
        let (refused, found) = own
            .findings
            .into_iter()
            .partition::<Vec<_>, _>(|finding| finding.kind == Kind::NotChecked);
        self.findings.extend(found);
        refused.into_iter().next().map(|finding| Finding {
            title: unread,
            ..finding
        })
    }
}

/// If SQL only accepts more because of a line end after the text, the rules are partly the same.
fn without_line_end(
    schema: &sql::Schema,
    item: &sql::Item,
    mut reading: rust::Reading,
    code: &str,
) -> rust::Reading {
    let Some((strict, why)) = schema.values_without_line_end(item) else {
        return reading;
    };
    if reading.unread.is_none() && strict.differences(&reading.values, code).is_empty() {
        reading.unread = Some(why);
    }
    let strict = strict.and(&Values::ascii());
    reading.ascii = reading
        .ascii
        .filter(|ascii| !strict.differences(ascii, code).is_empty());
    reading
}

const fn label(item: &sql::Item) -> &'static str {
    if item.is_type {
        "the SQL type"
    } else {
        "the SQL column"
    }
}

fn refused(name: &str, item: &sql::Item, why: &str, places: Vec<(Place, String)>) -> Finding {
    let place = (item.place.clone(), label(item).to_owned());
    Finding {
        kind: Kind::NotChecked,
        rule: None,
        title: format!("cannot compare {name}: {why}"),
        places: std::iter::once(place).chain(places).collect(),
        notes: Vec::new(),
    }
}

/// A finding for an SQL type without a Rust type, if it needs one.
fn missing(
    schema: &sql::Schema,
    name: &str,
    item: &sql::Item,
    values: &Values,
    code: &str,
) -> Option<Finding> {
    // A type without a rule is for free text. One that only others build on is not used itself.
    let is_free = match values {
        Values::Text(_) => !values.is_limited(),
        // The built-in type is the only limit.
        _ => item.checks.is_empty() && schema.base(item).is_none(),
    };
    let is_base = schema
        .items
        .values()
        .any(|other| other.is_type && schema.base(other) == Some(name));
    (!is_free && !is_base).then(|| Finding {
        kind: Kind::Missing,
        rule: None,
        title: format!("the SQL type {name} has no {code} type"),
        places: vec![(
            item.place.clone(),
            format!("there is no {code} type {}", rust_name(name)),
        )],
        notes: Vec::new(),
    })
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

/// A line of the list: `app.users.note`, or with its type `app.users.status = Status`.
struct KnownLine {
    /// Or an SQL type, if the line names a Rust type.
    column: String,
    ty: Option<String>,
    place: Place,
}

fn known_lines(path: &Path, text: &str) -> Vec<KnownLine> {
    let path: Arc<Path> = Arc::from(path);
    text.lines()
        .enumerate()
        .map(|(at, line)| (at, line.trim(), line.len() - line.trim_start().len()))
        .filter(|(_, line, _)| !line.is_empty() && !line.starts_with('#'))
        .map(|(at, line, indent)| {
            let (column, ty) = match line.split_once('=') {
                Some((column, ty)) => (column.trim(), Some(ty.trim().to_owned())),
                None => (line, None),
            };
            KnownLine {
                column: column.to_owned(),
                ty,
                place: Place {
                    path: Arc::clone(&path),
                    line: at + 1,
                    column: indent + 1,
                    width: line.chars().count(),
                },
            }
        })
        .collect()
}

/// Take the columns out that the list names. The findings are lines that name no such column, so
/// that the list only gets shorter.
fn accept_known(unnamed: &mut BTreeMap<String, Finding>, lines: Vec<KnownLine>) -> Vec<Finding> {
    lines
        .into_iter()
        .filter(|line| unnamed.remove(&line.column).is_none())
        .map(|line| Finding {
            kind: Kind::Outdated,
            rule: None,
            title: format!("{} is not a column that needs a type", line.column),
            places: vec![(line.place, "delete this line".to_owned())],
            notes: Vec::new(),
        })
        .collect()
}

/// Columns that do not leave their rule to a type. A text always needs one, a number or bytes only
/// if there is a rule.
fn unnamed(schema: &sql::Schema) -> BTreeMap<String, Finding> {
    schema
        .items
        .iter()
        .filter(|(_, item)| !item.is_type && !item.is_reference && schema.is_known(item))
        .filter(|(_, item)| !item.is_array)
        .filter(|(_, item)| schema.is_text(item) || !item.checks.is_empty())
        .filter_map(|(name, item)| {
            let label = match (schema.base(item), &item.checks[..]) {
                (Some(_), []) => return None,
                (Some(base), _) => format!("this column adds a rule to {base}"),
                (None, []) if item.is_list() => "this column lists its values".to_owned(),
                (None, []) => "this column takes any text".to_owned(),
                (None, _) => "this column has a rule of its own".to_owned(),
            };
            let finding = Finding {
                kind: Kind::Unnamed,
                rule: None,
                title: format!("{name} needs a type of its own"),
                places: vec![(item.place.clone(), label)],
                notes: Vec::new(),
            };
            Some((name.clone(), finding))
        })
        .collect()
}
