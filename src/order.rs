//! Whether a change of the schema and the code has a safe order: what the database refuses while only
//! one of the two is new.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Context as _;

use crate::compare::plain;
use crate::known::KnownLine;
use crate::load::Loaded;
use crate::report::{Finding, Kind};
use crate::rust::{Crate, Held, RustType};
use crate::sql::{Item, Schema};
use crate::{queries, stored};

/// The schema and the code of one version.
#[derive(Debug)]
pub struct Version {
    pub schema: Schema,
    pub source: Crate,
    pub code: Vec<Loaded>,
}

/// What a database with this schema refuses from this code, by the column and the part of the code.
/// If a column gets another type later, and that one accepts it, nobody can tell.
fn refused(schema: &Schema, version: &Version, lines: &[KnownLine]) -> BTreeMap<String, String> {
    let mut found = refused_now(&schema.with_types(false), version, lines);
    if schema.items.values().any(|item| item.retyped.is_some()) {
        let later = refused_now(&schema.with_types(true), version, lines);
        found.retain(|name, _| later.contains_key(name));
    }
    found
}

fn refused_now(
    schema: &Schema,
    version: &Version,
    lines: &[KnownLine],
) -> BTreeMap<String, String> {
    let source = &version.source;
    let mut found = BTreeMap::new();
    for (name, item) in &schema.items {
        for ty in held(schema, source, lines, (name, item)) {
            // Only what is certain.
            let Ok(values) = schema.values(item) else {
                continue;
            };
            let reading = source.values_beside(ty, &values).ok();
            let reading = reading.filter(|one| one.unread.is_none() && one.ascii.is_none());
            let Some(reading) = reading else {
                continue;
            };
            // A pattern can still tell capitals apart, so this only takes a refusal back.
            let is_same = item.collation.ignores_capitals && {
                let held = reading.values.without_capitals();
                values.without_capitals().beyond_missing(&held).is_none()
            };
            let example = values.beyond_missing(&reading.values);
            if let Some(example) = example.filter(|_| !is_same) {
                let text = format!("{name} refuses {example}, which {} allows", ty.name);
                found.insert(format!("{name} {}", ty.name), text);
            }
        }
        let Some((table, column)) = name.rsplit_once('.').filter(|_| !item.is_type) else {
            continue;
        };
        if item.takes_null != Some(false) || stored::is_shared(schema, name) {
            continue;
        }
        for field in source.fields(table, column) {
            if field.native.takes_null == Some(true) {
                let text = format!("{name} refuses NULL, which {} allows", field.name);
                found.insert(format!("{name} NULL {}", field.name), text);
            }
        }
    }
    let gone = stored::gone(schema, source).into_iter();
    found.extend(gone.map(|(name, finding)| (format!("{name} gone"), finding.title)));
    let (written, _) = queries::in_code(
        schema,
        source.language,
        &version.code,
        true,
        &mut Vec::new(),
    );
    found.extend(written.into_iter().map(|(_, finding)| {
        let place = finding.places.first().map(|(place, _)| place);
        let place = place.map(|place| format!(" ({}:{})", place.path.display(), place.line));
        let text = format!("{}{}", finding.title, place.unwrap_or_default());
        (finding.title, text)
    }));
    found
}

/// The types in the code that hold the column or the SQL type.
fn held<'a>(
    schema: &Schema,
    source: &'a Crate,
    lines: &[KnownLine],
    (name, item): (&str, &Item),
) -> Vec<&'a RustType> {
    let line = lines.iter().find(|line| line.column == name);
    if let Some(ty) = line.and_then(|line| line.ty.as_ref()) {
        return source.named(ty).into_iter().collect();
    }
    if item.is_type {
        let types = source.types.iter();
        return types
            .filter(|ty| !ty.is_row() && plain(&ty.name) == plain(name))
            .collect();
    }
    let Some((table, column)) = name.rsplit_once('.') else {
        return Vec::new();
    };
    if stored::is_shared(schema, name) {
        return Vec::new();
    }
    let fields = source.fields(table, column).into_iter();
    let types = fields.map(|field| match field.held {
        Held::Type(ty) => Some(ty),
        _ => None,
    });
    // Several structs can have the field. They have to agree.
    let types: Vec<_> = types.collect::<Option<_>>().unwrap_or_default();
    match &types[..] {
        [first, others @ ..] if others.iter().all(|other| std::ptr::eq(*other, *first)) => {
            vec![*first]
        }
        _ => Vec::new(),
    }
}

/// The lines about the order. If both orders fail, that is a finding.
pub fn order(
    old: &Version,
    new: &Version,
    lines: &[KnownLine],
    since: &str,
) -> (Vec<String>, Option<Finding>) {
    // What the same version refuses too has nothing to do with the order.
    let only = |schema: &Schema, version: &Version| {
        let mut all = refused(schema, version, lines);
        let always = refused(&version.schema, version, lines);
        all.retain(|name, _| !always.contains_key(name));
        all.into_values().collect::<Vec<_>>()
    };
    let new_code = only(&old.schema, new);
    let old_code = only(&new.schema, old);
    let migration = new_code
        .iter()
        .map(|why| format!("run the migration before the new code: in {since}, {why}"));
    let code = old_code
        .iter()
        .map(|why| format!("stop the code of {since} before the migration: after it, {why}"));
    let all: Vec<_> = migration.chain(code).collect();
    let is_stuck = !new_code.is_empty() && !old_code.is_empty();
    let finding = is_stuck.then(|| Finding {
        kind: Kind::Differ,
        rule: None,
        title: format!("the change since {since} has no safe order, split it"),
        places: Vec::new(),
        notes: all.clone(),
    });
    (if is_stuck { Vec::new() } else { all }, finding)
}

/// The files with these extensions below the paths, as they were in that version. Git only reads.
pub fn old_files(
    since: &str,
    paths: &[PathBuf],
    extensions: &[&str],
) -> anyhow::Result<BTreeMap<PathBuf, String>> {
    let mut found = BTreeMap::new();
    for path in paths {
        let (folder, file) = match path.is_dir() {
            true => (path.as_path(), None),
            false => (path.parent().unwrap_or(path), path.file_name()),
        };
        let folder = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let git = |arguments: &[&str]| {
            let mut command = Command::new("git");
            command.arg("-C").arg(folder).args(arguments);
            command
        };
        let tree = format!("{since}^{{tree}}");
        let tree = output(
            git(&[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &tree,
            ]),
            &[],
        )
        .with_context(|| {
            format!("git does not know the version {since}, a shallow clone has only the last one")
        })?;
        let tree = String::from_utf8(tree)?;
        let mut list = git(&["ls-tree", "-r", "-z", tree.trim()]);
        if let Some(file) = file {
            list.arg("--").arg(file);
        }
        let list = String::from_utf8_lossy(&output(list, &[])?).into_owned();
        let files = list.split('\0').filter_map(|line| {
            let (about, name) = line.split_once('\t')?;
            let id = about.strip_prefix("100")?.split(' ').nth(2)?;
            let extension = Path::new(name).extension()?.to_str()?;
            let own = file.map_or_else(|| path.join(name), |_| path.clone());
            extensions.contains(&extension).then_some((own, id))
        });
        let files: Vec<_> = files.collect();
        let ids: String = files.iter().map(|(_, id)| format!("{id}\n")).collect();
        let all = output(git(&["cat-file", "--batch"]), ids.as_bytes())?;
        let mut rest = &all[..];
        for (path, _) in files {
            // `<id> blob <size>`, a line end, the file and a line end.
            let line = rest.iter().position(|byte| *byte == b'\n');
            let (about, after) = rest.split_at(line.context("git gave no file")?);
            let about = String::from_utf8_lossy(about);
            let size = about
                .rsplit(' ')
                .next()
                .unwrap_or_default()
                .parse::<usize>();
            let size = size.with_context(|| format!("git gave {about}"))?;
            let text = after.get(1..=size).context("git gave less than the file")?;
            found.insert(path, String::from_utf8_lossy(text).into_owned());
            rest = after.get(size + 2..).unwrap_or_default();
        }
    }
    Ok(found)
}

fn output(mut command: Command, input: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running git")?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let mut all = Vec::new();
    // Git answers while it still reads, so both have to go on at the same time.
    std::thread::scope(|scope| {
        let written = scope.spawn(move || stdin.map(|mut pipe| pipe.write_all(input)));
        let read = stdout.map(|mut pipe| pipe.read_to_end(&mut all));
        read.transpose()?;
        written.join().ok().flatten().transpose()
    })
    .context("talking to git")?;
    let status = child.wait()?;
    anyhow::ensure!(status.success(), "git failed");
    Ok(all)
}
