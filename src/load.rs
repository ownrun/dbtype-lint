//! Find the files, and read the schema and the code of one version.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;

use crate::code::Language;
use crate::sql::database::Database;
use crate::sql::migrations;
use crate::typescript::prisma::{Prisma, is_prisma};
use crate::{go, java, order, python, rust, sql, typescript};

/// A file and its text.
pub(super) type Loaded = (Arc<Path>, String);

/// Read the files below each path that have the extension. Skip the SQL tests.
pub(super) fn files(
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

/// The files without those that take a migration back.
fn without_down(mut files: Vec<Loaded>) -> Vec<Loaded> {
    let all: BTreeSet<_> = files.iter().map(|(path, _)| Arc::clone(path)).collect();
    files.retain(|(path, _)| !migrations::is_down(path, |other| all.contains(other)));
    files
}

type Skips = fn(&Path) -> bool;

type Load<'a> = dyn FnMut(&Path, &[&str], Skips) -> anyhow::Result<Vec<Loaded>> + 'a;

/// Read the schema and the code. `load` gives the files below a path that have an extension.
pub(super) fn read(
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
    schema.leave_out_partitions();
    schema.doubt_retyped();
    schema.is_followed = !migrations.is_empty();
    let mut followed = migrations::Migrations::new(database);
    for path in migrations {
        let mut found = without_down(load(path, &["sql"], |_| false)?);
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
        Language::Python => |path| Language::Python.skips(path),
    };
    let mut all = Vec::new();
    for path in code {
        let source = path.join("src");
        let is_crate = language == Language::Rust && source.is_dir();
        let path = if is_crate { &source } else { path };
        all.extend(load(path, language.extensions(), skips)?);
    }
    if language == Language::Python {
        // Alembic has migrations in any folder. Their tables are those of their time.
        let is_revision = |text: &str| {
            let has = |start: &str| text.lines().any(|line| line.starts_with(start));
            has("down_revision") && has("revision")
        };
        all.retain(|(_, text)| !is_revision(text));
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
                    own.any(|own| plain(path).starts_with(own))
                };
                let others = without_down(others.concat()).into_iter();
                let others = others.filter(|(path, _)| !is_own(path)).collect();
                schema.dropped.forget_made(&others);
            }
            // Without these files, nobody can tell.
            Err(_) => schema.dropped.tables.clear(),
        }
    }
    let mut source = read_code(language, &all);
    source.tables = rust::Tables::new(&schema.tables, schema.items.keys());
    source.forget_rivals(&schema);
    Ok(order::Version {
        source,
        schema,
        code: all,
    })
}

/// The same files in an earlier version.
pub(super) fn old_version(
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

pub(super) fn read_code(language: Language, files: &[(Arc<Path>, String)]) -> rust::Crate {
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
        Language::Python => {
            let mut python = python::Python::default();
            files.for_each(|(path, text)| python.read(path, text));
            (source.types, source.findings) = python.finish();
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
