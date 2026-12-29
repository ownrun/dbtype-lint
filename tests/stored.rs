//! Columns without a rule, values in SQL, and the order of a change.

use std::path::{Path, PathBuf};
use std::process::Command;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/stored");

fn lint(folder: &Path, arguments: &[&str]) -> anyhow::Result<(String, Option<i32>)> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(folder)
        .args(arguments)
        .output()?;
    let text = [output.stdout, output.stderr].concat();
    Ok((String::from_utf8(text)?, output.status.code()))
}

/// The first line of each finding, and where it is in the code.
fn found(text: &str) -> Vec<&str> {
    let is_finding = |line: &&str| line.starts_with("differ:") || line.starts_with("outdated:");
    text.lines().filter(is_finding).collect()
}

#[test]
fn every_column_is_compared_with_its_field() -> anyhow::Result<()> {
    for language in ["rust", "go", "typescript", "java", "kotlin"] {
        let code = format!("--{language}");
        let (text, _) = lint(
            Path::new(FIXTURES),
            &["--sql", "schema.sql", &code, language],
        )?;
        let expected = std::fs::read_to_string(format!("{FIXTURES}/{language}.txt"))?;
        let expected: Vec<_> = expected.lines().collect();
        assert_eq!(found(&text), expected, "{language}");
    }
    Ok(())
}

#[test]
fn a_known_column_is_left_alone() -> anyhow::Result<()> {
    let arguments = ["--sql", "schema.sql", "--go", "go", "--known", "known.txt"];
    let (text, _) = lint(Path::new(FIXTURES), &arguments)?;
    let found = found(&text);
    assert!(
        found.iter().any(|line| line.contains("orders.amount")),
        "{text}"
    );
    let known = ["orders.status", "orders.note", "outdated"];
    let is_silent = |line: &&str| known.iter().all(|name| !line.contains(name));
    assert!(found.iter().all(is_silent), "{text}");
    Ok(())
}

#[test]
fn sqlite_keeps_any_number_in_any_column() -> anyhow::Result<()> {
    let arguments = [
        "--database",
        "sqlite",
        "--sql",
        "schema.sql",
        "--rust",
        "rust",
    ];
    let (text, _) = lint(Path::new(FIXTURES), &arguments)?;
    assert!(text.contains("orders.note can be NULL"), "{text}");
    assert!(
        !text.contains("do not fit") && !text.contains("other kinds"),
        "{text}"
    );
    Ok(())
}

/// A table and an enum with these values, and a column with this name.
fn write(folder: &Path, sql: &[&str], code: &[&str], column: &str) -> anyhow::Result<()> {
    let list = sql.iter().map(|value| format!("'{value}'"));
    let list = list.collect::<Vec<_>>().join(", ");
    std::fs::create_dir_all(folder.join("app/src"))?;
    std::fs::create_dir_all(folder.join("db"))?;
    std::fs::write(
        folder.join("db/schema.sql"),
        format!(
            "CREATE TABLE orders (id bigint PRIMARY KEY, \
             status text NOT NULL CHECK (status IN ({list})), {column} integer NOT NULL);\n"
        ),
    )?;
    let names = code.join(", ");
    let arms = code
        .iter()
        .map(|name| format!("Self::{name} => \"{name}\","));
    let arms: String = arms.collect();
    let reads = code
        .iter()
        .map(|name| format!("\"{name}\" => Ok(Self::{name}),"));
    let reads: String = reads.collect();
    let last = code.last().copied().unwrap_or_default();
    std::fs::write(
        folder.join("app/src/lib.rs"),
        format!(
            "pub enum Status {{ {names} }}
impl Status {{ pub fn as_str(&self) -> &'static str {{ match self {{ {arms} }} }} }}
impl std::str::FromStr for Status {{
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {{ match text {{ {reads} _ => Err(()) }} }}
}}
#[derive(Queryable, Selectable)]
#[diesel(table_name = orders)]
pub struct Order {{ pub id: i64, pub status: Status, pub {column}: i32 }}
const DONE: &str = \"UPDATE orders SET status = '{last}'\";
"
        ),
    )?;
    Ok(())
}

fn git(folder: &Path, arguments: &[&str]) -> anyhow::Result<()> {
    let own = ["-c", "user.name=test", "-c", "user.email=test@example.com"];
    let mut command = Command::new("git");
    command.current_dir(folder).args(own).args(arguments);
    // The settings of the person who runs the tests can ask for a signature.
    command.env("GIT_CONFIG_GLOBAL", "/dev/null");
    anyhow::ensure!(command.output()?.status.success(), "git {arguments:?}");
    Ok(())
}

#[test]
fn a_change_has_an_order() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("order");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    let both = ["New", "Paid"];
    write(&folder, &both, &both, "size")?;
    git(&folder, &["init", "--quiet"])?;
    git(&folder, &["add", "."])?;
    git(&folder, &["commit", "--quiet", "--message", "old"])?;
    let run = |since: &str| lint(&folder, &["--since", since, "--sql", "db", "--rust", "app"]);

    let (text, code) = run("HEAD")?;
    assert!(!text.contains("order:") && code == Some(0), "{text}");

    let all = ["New", "Paid", "Sent"];
    write(&folder, &all, &all, "size")?;
    let (text, code) = run("HEAD")?;
    assert!(
        text.contains("order: run the migration before the new code: in HEAD, orders.status refuses \"Sent\", which Status allows")
            && text.contains("can never hold `Sent` (app/src/lib.rs:10)"),
        "{text}"
    );
    assert_eq!(code, Some(0), "{text}");

    write(&folder, &["New"], &["New"], "size")?;
    let (text, code) = run("HEAD")?;
    assert!(
        text.contains("order: stop the code of HEAD before the migration: after it, orders.status refuses \"Paid\"")
            && !text.contains("run the migration before"),
        "{text}"
    );
    assert_eq!(code, Some(0), "{text}");

    write(&folder, &both, &both, "amount")?;
    let (text, code) = run("HEAD")?;
    assert!(
        text.contains("differ: the change since HEAD has no safe order")
            && text.contains("no column for Order.amount")
            && text.contains("no column for Order.size"),
        "{text}"
    );
    assert_eq!(code, Some(1), "{text}");

    let (text, code) = run("nothing")?;
    assert!(
        text.contains("git does not know the version nothing"),
        "{text}"
    );
    assert_eq!(code, Some(1), "{text}");
    let (text, _) = run("--help")?;
    assert!(
        text.contains("git does not know the version --help") || text.contains("error:"),
        "{text}"
    );
    Ok(())
}

/// `pg_dump` writes the options of a sequence into the statement of the table.
#[test]
fn an_identity_with_options_is_followed() -> anyhow::Result<()> {
    let arguments = ["--migrations", "dump.sql", "--java", "java"];
    let (text, _) = lint(Path::new(FIXTURES), &arguments)?;
    assert!(!text.contains("cannot read"), "{text}");
    assert!(
        text.contains("orders.status can never hold `lost`"),
        "{text}"
    );
    Ok(())
}

#[test]
fn old_code_cannot_fill_a_new_column() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("new_column");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::create_dir_all(folder.join("db"))?;
    std::fs::create_dir_all(folder.join("app"))?;
    let write = |total: &str, names: &str| {
        let table = format!("CREATE TABLE orders (id bigint PRIMARY KEY, code text{total});");
        std::fs::write(folder.join("db/schema.sql"), table)?;
        let code =
            format!("package app\n\nconst add = `INSERT INTO orders ({names}) VALUES (1)`\n");
        std::fs::write(folder.join("app/orders.go"), code)
    };
    write("", "id, code")?;
    git(&folder, &["init", "--quiet"])?;
    git(&folder, &["add", "."])?;
    git(&folder, &["commit", "--quiet", "--message", "old"])?;
    write(", total integer NOT NULL", "id, code, total")?;
    let (text, _) = lint(&folder, &["--since", "HEAD", "--sql", "db", "--go", "app"])?;
    let expected = "an INSERT leaves out orders.total, which needs a value";
    assert!(
        text.contains(expected) && !text.contains("order: run"),
        "{text}"
    );
    // With a default, the old code goes on.
    write(", total integer NOT NULL DEFAULT 0", "id, code, total")?;
    let arguments = ["--since", "HEAD", "--sql", "db", "--go", "app"];
    let (text, _) = lint(&folder, &arguments)?;
    assert!(!text.contains(expected), "{text}");
    Ok(())
}

/// PostgreSQL 18 gives the same answers for the statements in `keys.go`.
#[test]
fn sql_that_the_database_always_refuses_is_found() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("keys");
    let (text, _) = lint(&folder, &["--migrations", "migrations", "--go", "go"])?;
    let expected = std::fs::read_to_string(folder.join("go.txt"))?;
    let expected: Vec<_> = expected.lines().collect();
    assert_eq!(found(&text), expected, "{text}");
    assert!(text.contains("needs its `WHERE` too"), "{text}");
    // From inside the folder, the second database is still next to it.
    let inside = folder.join("migrations");
    let (text, _) = lint(&inside, &["--migrations", ".", "--go", "../go"])?;
    assert_eq!(found(&text), expected, "{text}");
    // Flyway runs this class before the migration that drops the table.
    let owner = ["differ: this SQL names `tags.id`, but reads nothing called tags"];
    let (text, _) = lint(&folder, &["--migrations", "migrations", "--java", "java"])?;
    assert_eq!(found(&text), owner, "{text}");
    let (text, _) = lint(&folder, &["--migrations", "migrations", "--rust", "rust"])?;
    assert_eq!(found(&text), owner, "{text}");
    Ok(())
}

/// A place such as `?`, `{}` or `${id}` is a value only where nothing else can stand.
#[test]
fn sql_with_values_and_joined_texts_is_read() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("filled");
    let cases = [
        (
            "go",
            8,
            "11 checked, 6 skipped, 1 about tables that are not in the SQL files, 1 not known to the parser, 4 put together from parts",
        ),
        (
            "typescript",
            3,
            "4 checked, 3 skipped, 3 put together from parts",
        ),
        ("rust", 2, "2 checked, 2 skipped, 2 put together from parts"),
        ("java", 1, "1 checked, 0 skipped"),
    ];
    for (language, count, coverage) in cases {
        let option = format!("--{language}");
        let (text, _) = lint(&folder, &["--migrations", "migrations", &option, language])?;
        let mut names: Vec<_> = found(&text)
            .iter()
            .filter_map(|line| line.split('`').nth(1))
            .filter(|name| *name != "gone")
            .map(str::to_owned)
            .collect();
        names.sort();
        let expected: Vec<_> = (1..=count).map(|at| format!("a{at}")).collect();
        assert_eq!(names, expected, "{text}");
        assert!(text.contains(coverage), "{text}");
    }
    // Each piece keeps its place.
    let (text, _) = lint(&folder, &["--migrations", "migrations", "--go", "go"])?;
    assert!(text.contains("go/users.go:9:10"), "{text}");
    assert!(text.contains("users.state can never hold `gone`"), "{text}");
    Ok(())
}

#[test]
fn findings_can_be_ignored_or_only_maybe_wrong() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("ignore");
    let options = ["--migrations", "migrations", "--go", "go"];
    let (text, _) = lint(&folder, &options)?;
    let outdated = |text: &str| {
        text.lines()
            .filter(|one| one.starts_with("outdated"))
            .count()
    };
    let differ = |text: &str| -> Vec<String> {
        let own = found(text).into_iter();
        let own = own.filter(|line| line.starts_with("differ"));
        own.map(str::to_owned).collect()
    };
    let sure = [
        "differ: the table users has no column `a4`, which this SQL names",
        "differ: the table users has no column `a3`, which this SQL names",
    ];
    assert_eq!(differ(&text), sure, "{text}");
    assert!(
        text.contains("nothing here breaks the rule null-comparison"),
        "{text}"
    );
    assert!(text.contains("this comment names no rule"), "{text}");
    assert_eq!(outdated(&text), 2, "{text}");
    assert!(text.contains("  = rule: unknown-column"), "{text}");
    assert!(
        text.contains("Maybe wrong: 2, see them with --maybe"),
        "{text}"
    );
    assert!(!text.contains("maybe: "), "{text}");

    let (text, _) = lint(&folder, &[&options[..], &["--maybe"]].concat())?;
    assert!(
        text.contains("maybe: the table users has no column `a5`"),
        "{text}"
    );
    assert!(text.contains("maybe: this SQL names `orders.id`"), "{text}");

    for ignored in ["unknown-column", "unknown-column=go/users.go"] {
        let (text, _) = lint(&folder, &[&options[..], &["--ignore", ignored]].concat())?;
        assert_eq!(differ(&text), Vec::<String>::new(), "{text}");
    }
    let (text, _) = lint(
        &folder,
        &[&options[..], &["--ignore", "unknown-column=src"]].concat(),
    )?;
    assert_eq!(differ(&text), sure, "{text}");
    Ok(())
}

/// Only a class or a struct for the rows counts. Others can be the body of a request.
#[test]
fn validators_of_fields_are_compared() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("validators");
    let cases = [
        (
            "typescript",
            vec![
                "match: users.code and User[\"code\"]",
                "match: users.kind and User[\"kind\"]",
                "match: users.level and User[\"level\"]",
                "match: users.slug and User[\"slug\"]",
                "partly: users.email accepts all that User[\"email\"] accepts, maybe more: cannot read the check `@IsEmail` (typescript/user.ts:14)",
                "differ: plans.code and planSchema[\"code\"] accept different values",
                "differ: users.age and User[\"age\"] accept different values",
                "differ: users.status and User[\"status\"] accept different values",
            ],
        ),
        (
            "rust",
            vec![
                "match: users.level and User.level",
                "match: users.slug and User.slug",
                "partly: users.email accepts all that User.email accepts, maybe more: cannot read this check (rust/user.rs:17)",
                "differ: users.age and User.age accept different values",
                "differ: users.code and User.code accept different values",
            ],
        ),
    ];
    for (language, expected) in cases {
        let option = format!("--{language}");
        let arguments = ["--verbose", "--sql", "schema.sql", &option, language];
        let (text, _) = lint(&folder, &arguments)?;
        let is_compared = |line: &&str| {
            let kinds = ["match: ", "partly: ", "differ: ", "not checked: "];
            kinds.iter().any(|kind| line.starts_with(kind))
        };
        let compared: Vec<_> = text.lines().filter(is_compared).collect();
        assert_eq!(compared, expected, "{text}");
    }
    Ok(())
}
