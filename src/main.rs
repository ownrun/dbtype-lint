use std::collections::BTreeMap;
use std::io::{ErrorKind, IsTerminal as _, Write};
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use clap::Parser;
use dbtype_lint::code::Language;
use dbtype_lint::queries::ignore::{MAYBE, RULES};
use dbtype_lint::report::{Finding, Kind, Printer, github_errors};
use dbtype_lint::sql::database::Database;
use dbtype_lint::{Report, check};

/// Check that SQL types and columns accept the same values as their Rust types.
#[derive(Debug, Parser)]
#[command(version, group = clap::ArgGroup::new("code").required(true))]
struct Arguments {
    /// SQL files or folders with the tables and types as they are now.
    /// The output of `pg_dump --schema-only` works too.
    #[arg(long, required_unless_present = "migrations", num_args = 1..)]
    sql: Vec<PathBuf>,

    /// Folders with SQL migrations. They are followed in the order of their names.
    #[arg(long, num_args = 1..)]
    migrations: Vec<PathBuf>,

    /// The database that the SQL is for.
    #[arg(long, value_enum, default_value_t)]
    database: Database,

    /// Rust crates, folders or files.
    #[arg(long, num_args = 1.., group = "code")]
    rust: Vec<PathBuf>,

    /// Go folders or files, instead of Rust.
    #[arg(long, num_args = 1.., group = "code")]
    go: Vec<PathBuf>,

    /// TypeScript folders or files, instead of Rust.
    #[arg(long, num_args = 1.., group = "code")]
    typescript: Vec<PathBuf>,

    /// Java folders or files, instead of Rust. Kotlin files in them are read too.
    #[arg(long, num_args = 1.., group = "code")]
    java: Vec<PathBuf>,

    /// Kotlin folders or files, instead of Rust. Java files in them are read too.
    #[arg(long, num_args = 1.., group = "code")]
    kotlin: Vec<PathBuf>,

    /// Python folders or files, instead of Rust.
    #[arg(long, num_args = 1.., group = "code")]
    python: Vec<PathBuf>,

    /// A file with columns that may go without a type or a comparison for now, one on each line, such as
    /// `shop.orders.note`. Lines that are not needed anymore are errors. With a type, such as
    /// `shop.orders.status = OrderStatus`, the column is compared with that type. It can be an SQL
    /// type instead of a column.
    #[arg(long)]
    known: Option<PathBuf>,

    /// An earlier version in git, such as `origin/main`. Print whether the migration or the new code
    /// has to come first, and find changes where both orders fail.
    #[arg(long)]
    since: Option<String>,

    /// A rule for SQL in the code that should find nothing, such as `unknown-column`, or nothing in a
    /// folder or file, such as `unknown-column=src/old`.
    #[arg(long, num_args = 1.., value_parser = ignored)]
    ignore: Vec<(String, Option<PathBuf>)>,

    /// Also print what looks wrong when the linter cannot be sure. It is never a reason to fail.
    #[arg(long)]
    maybe: bool,

    /// Also print the findings in the way that makes GitHub show them at their lines. The action does it.
    #[arg(long)]
    github: bool,

    /// Also print the pairs that match.
    #[arg(long)]
    verbose: bool,
}

impl Arguments {
    fn code(&self) -> (Language, &[PathBuf]) {
        if !self.go.is_empty() {
            (Language::Go, &self.go)
        } else if !self.typescript.is_empty() {
            (Language::TypeScript, &self.typescript)
        } else if !self.java.is_empty() {
            (Language::Java, &self.java)
        } else if !self.kotlin.is_empty() {
            (Language::Kotlin, &self.kotlin)
        } else if !self.python.is_empty() {
            (Language::Python, &self.python)
        } else {
            (Language::Rust, &self.rust)
        }
    }
}

fn ignored(text: &str) -> Result<(String, Option<PathBuf>), String> {
    let (rule, path) = match text.split_once('=') {
        Some((rule, path)) => (rule, Some(PathBuf::from(path))),
        None => (text, None),
    };
    match RULES.contains(&rule) {
        true => Ok((rule.to_owned(), path)),
        false => Err(format!("the rules are {}", RULES.join(", "))),
    }
}

fn print(out: &mut impl Write, report: Report, arguments: &Arguments) -> std::io::Result<()> {
    if arguments.github {
        let findings = report.findings.iter();
        let certain: Vec<_> = findings.filter(|one| one.kind != Kind::Maybe).collect();
        for error in github_errors(&certain) {
            writeln!(out, "{error}")?;
        }
    }
    let printer = Printer::new(report.sources, std::io::stdout().is_terminal());
    if arguments.verbose {
        for (name, ty) in &report.matches {
            writeln!(out, "match: {name} and {ty}")?;
        }
    }
    for partly in &report.partly {
        let (sql, rust, unread) = (&partly.sql, &partly.rust, &partly.unread);
        writeln!(
            out,
            "partly: {sql} accepts all that {rust} accepts, maybe more: {unread} ({})",
            unread.place
        )?;
    }
    // They cannot fail, but nobody should think that they are checked.
    for (what, place) in &report.left_out {
        writeln!(out, "left out: {what} ({place})")?;
    }
    for line in &report.order {
        writeln!(out, "order: {line}")?;
    }
    let is_shown = |finding: &&Finding| arguments.maybe || finding.kind != Kind::Maybe;
    for finding in report.findings.iter().filter(is_shown) {
        writeln!(out, "{}", printer.print(finding))?;
    }
    let count = |kind: Kind| report.findings.iter().filter(|f| f.kind == kind).count();
    let known = if arguments.known.is_some() {
        let outdated = count(Kind::Outdated);
        format!(", {} known, {outdated} outdated", report.known)
    } else {
        String::new()
    };
    writeln!(
        out,
        "{} match, {} partly, {} differ, {} missing, {} unnamed, {} not checked, {} left out{known}",
        report.matches.len(),
        report.partly.len(),
        count(Kind::Differ),
        count(Kind::Missing),
        count(Kind::Unnamed),
        count(Kind::NotChecked),
        report.left_out.len(),
    )?;
    let skipped = &report.coverage.skipped;
    if arguments.verbose {
        for (why, place) in skipped {
            writeln!(out, "SQL skipped: {why} ({place})")?;
        }
    }
    if report.coverage.checked + skipped.len() > 0 {
        let mut reasons = BTreeMap::new();
        for (why, _) in skipped {
            *reasons.entry(*why).or_insert(0) += 1;
        }
        let reasons = reasons
            .iter()
            .map(|(why, count)| format!(", {count} {why}"));
        writeln!(
            out,
            "SQL in the code: {} checked, {} skipped{}",
            report.coverage.checked,
            skipped.len(),
            reasons.collect::<String>()
        )?;
    }
    let maybe = count(Kind::Maybe);
    if maybe > 0 {
        let hint = if arguments.maybe {
            ""
        } else {
            ", see them with --maybe"
        };
        writeln!(out, "Maybe wrong: {maybe}{hint}")?;
    }
    Ok(())
}

/// Rules are read by functions that call themselves, and each `OR` in a rule goes one step deeper.
/// shortcut: enough for tens of thousands of them. A longer rule still ends the program.
const STACK: usize = 256 << 20;

fn main() -> anyhow::Result<ExitCode> {
    let arguments = Arguments::parse();
    let (language, code) = arguments.code();
    let run = || {
        check(
            arguments.database,
            &arguments.sql,
            &arguments.migrations,
            language,
            code,
            arguments.known.as_deref(),
            arguments.since.as_deref(),
        )
    };
    let mut report = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(STACK);
        let thread = thread.spawn_scoped(scope, run).context("starting")?;
        thread.join().unwrap_or_else(|panic| resume_unwind(panic))
    })?;
    report.findings.retain(|one| {
        // These are as much about the code as about the column.
        let count = match one.rule {
            Some(rule) if MAYBE.contains(&rule) => one.places.len(),
            _ => 1,
        };
        !arguments.ignore.iter().any(|(rule, path)| {
            let is_there = |path: &PathBuf| {
                let mut places = one.places.iter().take(count);
                places.any(|(place, _)| place.path.starts_with(path))
            };
            one.rule == Some(rule) && path.as_ref().is_none_or(is_there)
        })
    });
    let is_wrong = report.findings.iter().any(|one| one.kind != Kind::Maybe);
    match print(&mut std::io::stdout().lock(), report, &arguments) {
        // Whoever reads it has seen enough, such as `head`.
        Err(err) if err.kind() == ErrorKind::BrokenPipe => {}
        printed => printed.context("printing")?,
    }
    Ok(match is_wrong {
        true => ExitCode::FAILURE,
        false => ExitCode::SUCCESS,
    })
}
