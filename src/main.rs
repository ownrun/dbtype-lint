use std::collections::BTreeMap;
use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use dbtype_lint::check;
use dbtype_lint::code::Language;
use dbtype_lint::database::Database;
use dbtype_lint::report::{Kind, Printer};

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

    /// Also print the pairs that match.
    #[arg(long)]
    verbose: bool,
}

fn main() -> anyhow::Result<ExitCode> {
    let arguments = Arguments::parse();
    let (language, code) = if !arguments.go.is_empty() {
        (Language::Go, &arguments.go)
    } else if !arguments.typescript.is_empty() {
        (Language::TypeScript, &arguments.typescript)
    } else if !arguments.java.is_empty() {
        (Language::Java, &arguments.java)
    } else if !arguments.kotlin.is_empty() {
        (Language::Kotlin, &arguments.kotlin)
    } else {
        (Language::Rust, &arguments.rust)
    };
    let report = check(
        arguments.database,
        &arguments.sql,
        &arguments.migrations,
        language,
        code,
        arguments.known.as_deref(),
        arguments.since.as_deref(),
    )?;
    let printer = Printer::new(report.sources, std::io::stdout().is_terminal());
    if arguments.verbose {
        report
            .matches
            .iter()
            .for_each(|(name, ty)| println!("match: {name} and {ty}"));
    }
    report.partly.iter().for_each(|partly| {
        let (sql, rust, unread) = (&partly.sql, &partly.rust, &partly.unread);
        println!(
            "partly: {sql} accepts all that {rust} accepts, maybe more: {unread} ({}:{})",
            unread.place.path.display(),
            unread.place.line
        );
    });
    // They cannot fail, but nobody should think that they are checked.
    report.left_out.iter().for_each(|(what, place)| {
        println!("left out: {what} ({}:{})", place.path.display(), place.line);
    });
    let order = report.order.iter();
    order.for_each(|line| println!("order: {line}"));
    report
        .findings
        .iter()
        .for_each(|finding| println!("{}", printer.print(finding)));
    let count = |kind: Kind| report.findings.iter().filter(|f| f.kind == kind).count();
    let known = if arguments.known.is_some() {
        let outdated = count(Kind::Outdated);
        format!(", {} known, {outdated} outdated", report.known)
    } else {
        String::new()
    };
    println!(
        "{} match, {} partly, {} differ, {} missing, {} unnamed, {} not checked, {} left out{known}",
        report.matches.len(),
        report.partly.len(),
        count(Kind::Differ),
        count(Kind::Missing),
        count(Kind::Unnamed),
        count(Kind::NotChecked),
        report.left_out.len(),
    );
    let skipped = &report.coverage.skipped;
    if arguments.verbose {
        for (why, place) in skipped {
            println!(
                "SQL skipped: {why} ({}:{})",
                place.path.display(),
                place.line
            );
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
        println!(
            "SQL in the code: {} checked, {} skipped{}",
            report.coverage.checked,
            skipped.len(),
            reasons.collect::<String>()
        );
    }
    Ok(if report.findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
