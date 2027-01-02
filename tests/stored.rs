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
    for language in ["rust", "go", "typescript", "java", "kotlin", "python"] {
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
fn python_code_for_another_database_is_skipped() -> anyhow::Result<()> {
    let arguments = "--database sqlite --sql lite.sql --python lite";
    let arguments: Vec<_> = arguments.split(' ').collect();
    let (text, _) = lint(Path::new(FIXTURES), &arguments)?;
    assert!(found(&text).is_empty(), "{text}");
    let expected = "SQL in the code: 1 checked, 2 skipped, 2 for another database";
    assert!(text.contains(expected), "{text}");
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

fn insert(sql: &str) -> String {
    format!("const INSERT: &str = \"INSERT INTO orders {sql}\";")
}

/// Only the first type of a column counts for the order, not one that a later statement gives it.
#[test]
fn the_order_counts_the_first_type_of_a_column() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("retyped");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::create_dir_all(&folder)?;
    let table = "CREATE TABLE orders (id bigint PRIMARY KEY, status varchar(3) NOT NULL);";
    let code = |more: &str| {
        format!(
            "#[derive(sqlx::FromRow)] pub struct Order {{ pub id: i64, pub status: Status }}
            #[derive(sqlx::Type)] pub enum Status {{ New {more} }}"
        )
    };
    std::fs::write(folder.join("db.sql"), table)?;
    std::fs::write(folder.join("code.rs"), code(""))?;
    git(&folder, &["init", "--quiet"])?;
    git(&folder, &["add", "."])?;
    git(&folder, &["commit", "--quiet", "--message", "old"])?;
    let run = || {
        lint(
            &folder,
            &["--since", "HEAD", "--sql", "db.sql", "--rust", "code.rs"],
        )
    };

    std::fs::write(folder.join("code.rs"), code(", Paid"))?;
    std::fs::write(folder.join("db.sql"), table.replace("(3)", "(4)"))?;
    let (text, _) = run()?;
    assert!(text.contains("order: run the migration before"), "{text}");
    let later = "ALTER TABLE orders ALTER COLUMN status TYPE varchar(8);";
    let wider = table.replace("(3)", "(4)");
    std::fs::write(folder.join("db.sql"), format!("{wider}\n{later}"))?;
    let (text, _) = run()?;
    assert!(text.contains("order: run the migration before"), "{text}");
    // Both versions refuse `Paid` with their first type.
    std::fs::write(folder.join("db.sql"), format!("{table}\n{later}"))?;
    let (text, _) = run()?;
    let is_done = text.contains("unnamed: orders.status");
    let has_order = text.contains("order:") || text.contains("no safe order");
    assert!(is_done && !has_order, "{text}");

    // These are reasons for an order, whatever the later type is.
    let key = |name: &str| {
        insert(&format!(
            "({name}) VALUES (1) ON CONFLICT ({name}) DO NOTHING"
        ))
    };
    let cases = [
        (
            "id int, a int",
            insert("(id, a) VALUES (1, 1)"),
            "id int, b int",
            insert("(id, b) VALUES (1, 1)"),
            "b",
        ),
        (
            "a int UNIQUE, b int",
            key("a"),
            "a int, b int UNIQUE",
            key("b"),
            "b",
        ),
        (
            "a int NOT NULL, b int",
            insert("(a) VALUES (1)"),
            "a int, b int NOT NULL",
            insert("(b) VALUES (1)"),
            "a",
        ),
        (
            "a varchar(3), b int",
            insert("(b, a) VALUES (1, 'New')"),
            "a varchar(8)",
            insert("(a) VALUES ('Paid')"),
            "a",
        ),
    ];
    for (old, old_code, new, new_code, retyped) in cases {
        std::fs::write(
            folder.join("db.sql"),
            format!("CREATE TABLE orders ({old});"),
        )?;
        std::fs::write(folder.join("code.rs"), old_code)?;
        git(
            &folder,
            &[
                "commit",
                "--quiet",
                "--allow-empty",
                "--all",
                "--message",
                "next",
            ],
        )?;
        let ty = if new.contains("varchar") {
            "varchar(16)"
        } else {
            "bigint"
        };
        let later = format!("ALTER TABLE orders ALTER COLUMN {retyped} TYPE {ty};");
        std::fs::write(
            folder.join("db.sql"),
            format!("CREATE TABLE orders ({new});\n{later}"),
        )?;
        std::fs::write(folder.join("code.rs"), new_code)?;
        let (text, _) = run()?;
        assert!(text.contains("no safe order"), "{new}: {text}");
    }
    Ok(())
}

/// The order knows no later types and no names of SeaORM.
#[test]
fn an_order_is_not_given_for_what_is_not_certain() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("certain");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::create_dir_all(&folder)?;
    git(&folder, &["init", "--quiet"])?;
    let model = |more: &str| {
        format!(
            "#[derive(EnumIter, DeriveActiveEnum)]
            #[sea_orm(rs_type = \"String\", db_type = \"Text\", rename_all = \"lowercase\")]
            pub enum Status {{ New, Paid }}
            #[derive(DeriveEntityModel)] #[sea_orm(table_name = \"orders\")]
            pub struct Model {{ #[sea_orm(primary_key)] pub id: i32, pub status: Status, {more} }}"
        )
    };
    let cases = [
        (
            "postgres",
            "CREATE TABLE orders (id int PRIMARY KEY, status varchar(3) NOT NULL, more int);
            ALTER TABLE orders ALTER COLUMN status TYPE varchar(8);",
            model("pub more: Option<i32>"),
            "CREATE TABLE orders (id int PRIMARY KEY, status varchar(8) NOT NULL);",
            model(""),
            "order: stop the code of HEAD before the migration",
        ),
        (
            "mysql",
            "CREATE TABLE orders (id int PRIMARY KEY, status varchar(8) NOT NULL);",
            model(""),
            "CREATE TABLE orders (id int PRIMARY KEY, more int,
            status varchar(8) NOT NULL CHECK (status IN ('NEW', 'PAID'))) COLLATE=utf8mb4_0900_ai_ci;",
            model("pub more: Option<i32>"),
            "order: run the migration before the new code",
        ),
        (
            "mysql",
            "CREATE TABLE orders (a int);",
            insert("(a) VALUES (1)"),
            "CREATE TABLE orders (a int, b int NOT NULL);
            ALTER TABLE orders MODIFY b bigint NOT NULL;",
            insert("(a, b) VALUES (1, 2)"),
            "no safe order",
        ),
        (
            "postgres",
            "CREATE TABLE orders (country varchar(2), more int);
            ALTER TABLE orders ALTER COLUMN country TYPE char(3);",
            insert("(country, more) VALUES ('US', 1)"),
            "CREATE TABLE orders (country varchar(2));
            ALTER TABLE orders ALTER COLUMN country TYPE varchar(3);",
            insert("(country) VALUES ('USA')"),
            "order: stop the code of HEAD before the migration",
        ),
    ];
    for (database, old, old_code, new, new_code, expected) in cases {
        std::fs::write(folder.join("db.sql"), old)?;
        std::fs::write(folder.join("code.rs"), old_code)?;
        git(&folder, &["add", "."])?;
        git(&folder, &["commit", "--quiet", "--message", "old"])?;
        std::fs::write(folder.join("db.sql"), new)?;
        std::fs::write(folder.join("code.rs"), new_code)?;
        let files = ["--since", "HEAD", "--sql", "db.sql", "--rust", "code.rs"];
        let (text, _) = lint(&folder, &[&["--database", database], &files[..]].concat())?;
        assert!(text.contains(expected), "{new}: {text}");
    }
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

    let (text, _) = lint(&folder, &[&options[..], &["--maybe", "--github"]].concat())?;
    let shown = || text.lines().filter(|one| one.starts_with("::error "));
    assert!(shown().any(|one| one.contains("no column `a4`")), "{text}");
    assert!(shown().all(|one| !one.contains("`a5`")), "{text}");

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

/// The lines about columns that hold less than the code allows.
fn lengths(folder: &str, arguments: &[&str]) -> anyhow::Result<Vec<String>> {
    let folder = PathBuf::from(FIXTURES)
        .with_file_name("lengths")
        .join(folder);
    let (text, _) = lint(&folder, &[&["--maybe"], arguments].concat())?;
    let is_length = |line: &&str| line.contains(" character") && line.contains(", and ");
    let lines = text.lines().filter(is_length);
    Ok(lines.map(str::to_owned).collect())
}

#[test]
fn texts_that_are_too_long_for_their_column_are_found() -> anyhow::Result<()> {
    for language in ["rust", "go", "typescript", "java", "kotlin"] {
        let code = format!("--{language}");
        let found = lengths("", &["--sql", "schema.sql", &code, language])?;
        let mut expected = vec![
            "maybe: users.code holds 20 characters, and user.code allows 30",
            "maybe: users.email holds 20 characters, and user.email allows 50",
            "maybe: users.slug holds 20 characters, and user.slug allows 40",
            "maybe: users.status holds 8 characters, and user.status allows 11",
            "maybe: users.title holds 20 characters, and user.title has no limit",
        ];
        if language == "go" {
            // The tags have no patterns.
            expected.remove(2);
        }
        let found: Vec<_> = found.iter().map(|line| line.to_lowercase()).collect();
        assert_eq!(found, expected, "{language}");
    }
    Ok(())
}

#[test]
fn lengths_of_sqlalchemy_count() -> anyhow::Result<()> {
    let arguments = ["--sql", "schema.sql", "--python", "python"];
    let expected = [
        "maybe: users.code holds 20 characters, and User.code allows 30",
        "maybe: users.slug holds 20 characters, and User.slug allows 40",
        "maybe: users.status holds 8 characters, and User.status allows 11",
    ];
    assert_eq!(lengths("", &arguments)?, expected);
    let folder = PathBuf::from(FIXTURES).with_file_name("lengths");
    let (text, _) = lint(&folder, &arguments)?;
    assert!(!text.contains("has no column"), "{text}");
    let sqlite = ["--database", "sqlite"];
    assert!(lengths("", &[&sqlite[..], &arguments].concat())?.is_empty());
    Ok(())
}

#[test]
fn only_plain_lengths_that_are_too_short_are_found() -> anyhow::Result<()> {
    let all = ["--sql", "unsure.sql", "--typescript", "unsure"];
    let linked = "maybe: plans.linked holds 20 characters, and Plan.linked allows 30";
    let mut expected = vec![
        "maybe: plans.code holds 20 characters, and Plan.code allows 30",
        "maybe: plans.huge holds 20 characters, and Plan.huge allows 2147483647",
        linked,
        "maybe: plans.one holds 1 character, and Plan.one allows 11",
        "maybe: plans.state holds 5 characters, and Plan.state allows 11",
    ];
    assert_eq!(lengths("", &all)?, expected);
    // The comparison with the type that the line names says it already.
    expected.retain(|line| *line != linked);
    let known = [&all[..], &["--known", "linked.txt"]].concat();
    assert_eq!(lengths("", &known)?, expected);
    // SQLite keeps a text of any length.
    let sqlite = ["--database", "sqlite", "--sql", "schema.sql"];
    assert!(lengths("", &[&sqlite[..], &["--java", "java"]].concat())?.is_empty());
    Ok(())
}

#[test]
fn a_length_says_what_is_not_clear() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("lengths");
    let run = |arguments: &[&str]| lint(&folder, &[&["--maybe"], arguments].concat());
    let (text, _) = run(&["--sql", "unsure.sql", "--typescript", "unsure"])?;
    assert!(text.contains("  = several types could hold it, and they do not agree\n"));
    assert!(text.contains("  = example: the column refuses \"in_progress\"\n"));
    let (text, _) = run(&["--sql", "schema.sql", "--go", "go"])?;
    assert!(text.contains("  = the code can have constants that it never stores\n"));
    assert!(text.contains("  = cannot read the check `email`\n"));
    // The line that made the column has another length.
    let (text, _) = run(&["--migrations", "migrations", "--java", "java"])?;
    assert!(text.contains("2_shorter.sql:1:"), "{text}");
    Ok(())
}

/// The list has nearly every column without a type.
#[test]
fn a_length_is_only_hidden_by_its_rule() -> anyhow::Result<()> {
    let arguments = ["--sql", "schema.sql", "--java", "java"];
    let all = lengths("", &arguments)?;
    let with = |more: &[&str]| lengths("", &[&arguments[..], more].concat());
    assert_eq!(with(&["--known", "known.txt"])?, all);
    assert_eq!(with(&["--ignore", "text-length=go"])?, all);
    for ignored in ["text-length", "text-length=schema.sql", "text-length=java"] {
        let more = ["--ignore", "unknown-column=java", "--ignore", ignored];
        assert!(with(&more)?.is_empty(), "{ignored}");
    }
    // The name of the folder is one of migrations, and one of the comments hides nothing.
    let folder = PathBuf::from(FIXTURES).with_file_name("lengths");
    let arguments = ["--maybe", "--sql", "schema.sql", "--java", "folders"];
    let (text, _) = lint(&folder, &arguments)?;
    assert!(
        !text.contains(" allows ") && !text.contains("text-length"),
        "{text}"
    );
    Ok(())
}

/// This took minutes.
#[test]
fn a_large_limit_is_no_problem() -> anyhow::Result<()> {
    let found = lengths("", &["--sql", "schema.sql", "--rust", "large"])?;
    let expected = [
        "maybe: users.code holds 20 characters, and User.code allows 10485760",
        "maybe: users.name holds 20 characters, and User.name has no limit",
    ];
    assert_eq!(found, expected);
    Ok(())
}

/// `users` is a partition or a table that cannot be read, so the query is not about `auth.users`.
#[test]
fn a_table_that_is_not_followed_keeps_its_name() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("not_followed");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join("a.rs"),
        "fn a() { sqlx::query(\"SELECT name FROM users WHERE id = 1\"); }",
    )?;
    let auth = "CREATE TABLE auth.users (id bigint NOT NULL);";
    let whole = "CREATE TABLE people (id bigint NOT NULL, name text) PARTITION BY LIST (id);";
    for (users, is_found) in [
        ("CREATE TABLE users PARTITION OF people DEFAULT;", false),
        (
            "CREATE TABLE users (id bigint, name text WHAT IS THIS);",
            false,
        ),
        (
            "CREATE TABLE users (id bigint); ALTER TABLE users ADD name text WHAT IS THIS;",
            false,
        ),
        ("", true),
    ] {
        std::fs::write(folder.join("1.sql"), format!("{auth}{whole}{users}"))?;
        for option in ["--migrations", "--sql"] {
            let (text, _) = lint(&folder, &[option, "1.sql", "--rust", "a.rs"])?;
            assert_eq!(text.contains("has no column `name`"), is_found, "{text}");
        }
    }
    Ok(())
}

/// PostgreSQL cuts a name after 63 bytes, and code can use both.
#[test]
fn a_name_that_the_database_cuts_is_the_same() -> anyhow::Result<()> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cut_names");
    std::fs::create_dir_all(&folder)?;
    let long = "begrunnelsen_er_mangelfull_eller_ikke_skriftliggjort_i_vedtaket_";
    let sql = format!(
        "CREATE TABLE notes (id int NOT NULL, {long}one text, {}_og_i_saken boolean NOT NULL);",
        "klagefristen_er_oversittet_og_det_er_ikke_kommentert_i_klagen"
    );
    std::fs::write(folder.join("1.sql"), sql)?;
    let code = format!(
        "@Entity @Table(name = \"notes\") class Note(
           @Id val id: Int,
           @Column(name = \"{}\") val one: String?,
           val klagefristenErOversittetOgDetErIkkeKommentertIKlagenOgISaken: Boolean,
           @Column(name = \"{long}\") val other: String?,
           @Column(name = \"begrunnelsen\") val gone: String?,
         )
         interface Notes : JpaRepository<Note, Int> {{
           @Query(\"SELECT {long}one, {} FROM notes\", nativeQuery = true) fun all(): List<String>
         }}",
        &long[..63],
        &long[..63],
    );
    std::fs::write(folder.join("Note.kt"), code)?;
    let (text, _) = lint(&folder, &["--migrations", ".", "--kotlin", "."])?;
    let differ: Vec<_> = text
        .lines()
        .filter(|line| line.contains("differ: "))
        .collect();
    assert_eq!(
        differ,
        ["differ: the table notes has no column for Note.gone"],
        "{text}"
    );
    Ok(())
}

/// A script can add the column to all tables, also if it names none of them.
#[test]
fn a_loop_over_all_tables_can_add_the_column() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("embedded/loop");
    for steps in ["steps", "function.sql"] {
        let arguments = ["--migrations", steps, "--typescript", "typescript"];
        let (text, _) = lint(&folder, &arguments)?;
        assert!(found(&text).is_empty(), "{text}");
    }
    // Without that script, the column is missing.
    let first = [
        "--migrations",
        "steps/1_tables.sql",
        "--typescript",
        "typescript",
    ];
    let (text, _) = lint(&folder, &first)?;
    let gone = "differ: the table orders has no column for Audited.editor";
    assert_eq!(found(&text), [gone], "{text}");
    Ok(())
}

/// `Order` has `status` from `Audit`, which it embeds or extends.
#[test]
fn fields_of_embedded_structs_and_bases_count() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("embedded");
    let common = [
        "customers.kind and Kind",
        "invoices.status and Status",
        "items.state and ItemState",
        "orders.mode and Mode",
        "orders.origin and Origin",
        "orders.status and Status",
    ];
    // Only GORM and Bun put a text before the names. An interface does not say who writes NULL.
    let null = |field: &str| format!("differ: orders.created_by can be NULL, and {field} cannot");
    let gone = |field: &str| format!("differ: the table tickets has no column for {field}");
    let cases = [
        (
            "go",
            vec![
                "orders.author_role and Role",
                "tickets.size and Kind",
                "tickets.status and Status",
            ],
            vec![null("Audit.CreatedBy"), gone("Tracked.Gone")],
            1,
        ),
        ("rust", vec![], vec![null("Audit.created_by")], 3),
        (
            "typescript",
            vec!["tickets.size and Kind", "tickets.status and Status"],
            vec![gone("Tracked.gone")],
            1,
        ),
    ];
    for (language, more, differs, hidden) in cases {
        let code = format!("--{language}");
        let arguments = [
            "--verbose",
            "--maybe",
            "--sql",
            "schema.sql",
            &code,
            language,
        ];
        let (text, _) = lint(&folder, &arguments)?;
        let matches = text.lines().filter_map(|line| line.strip_prefix("match: "));
        let mut expected = [&common[..], &more].concat();
        expected.sort_unstable();
        assert_eq!(matches.collect::<Vec<_>>(), expected, "{text}");
        assert_eq!(found(&text), differs, "{text}");
        // Two structs have `level`, and the others are from structs of other tables.
        for unclear in ["orders.level", "orders.kind", "order_items.state"] {
            assert!(text.contains(&format!("unnamed: {unclear} ")), "{text}");
        }
        // It is unclear whether these fields hold the columns, so there is no claim at all.
        let unclear = text
            .lines()
            .filter(|line| line.starts_with("unnamed: parcels."));
        assert_eq!(unclear.count(), 9, "{text}");
        // `dropped` has a field that is no column. Rust has no struct for the table.
        let hides = text
            .lines()
            .filter(|line| line.starts_with("unnamed: tickets."));
        assert_eq!(hides.count(), hidden, "{text}");
    }
    Ok(())
}

/// `orders.status` and `OrderStatus`, although the field is a plain text.
#[test]
fn names_of_the_table_and_the_column_lead_to_a_type() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("guessed");
    let starts = |text: &str, kind: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| line.starts_with(kind));
        lines.map(str::to_owned).collect()
    };
    let cases = [
        (
            "rust",
            // `user_orders.status` is not for `OrderStatus`, and `OrderColor` is there twice.
            vec![
                "match: orders.status and OrderStatus",
                "match: secret_proposals.kind and ProposalKind",
            ],
            1,
        ),
        ("java", vec!["match: orders.status and Order$Status"], 0),
        (
            "typescript",
            vec!["match: orders.status and OrderStatus"],
            1,
        ),
    ];
    for (language, matches, maybes) in cases {
        let code = format!("--{language}");
        let arguments = [
            "--verbose",
            "--maybe",
            "--sql",
            "schema.sql",
            &code,
            language,
        ];
        let (text, _) = lint(&folder, &arguments)?;
        assert_eq!(starts(&text, "match: "), matches, "{text}");
        assert_eq!(starts(&text, "maybe: ").len(), maybes, "{text}");
        assert!(found(&text).is_empty(), "{text}");
    }

    // A guess that differs changes nothing else, and its rule hides it.
    let arguments = ["--sql", "schema.sql", "--rust", "rust"];
    let with = |more: &[&str]| lint(&folder, &[&arguments[..], more].concat());
    let (text, _) = with(&["--maybe"])?;
    let differs = ["maybe: orders.size and OrderSize accept different values"];
    assert_eq!(starts(&text, "maybe: "), differs);
    assert!(text.contains("unnamed: orders.size "), "{text}");
    assert!(text.contains("`orders.size = OrderSize`"), "{text}");
    for ignored in ["guessed-type", "guessed-type=rust"] {
        let (text, _) = with(&["--ignore", ignored])?;
        assert!(!text.contains("Maybe wrong"), "{text}");
    }

    // The lines of a list stay as they are, and a maybe does not fail.
    let (text, code) = with(&["--known", "known.txt", "--maybe"])?;
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(starts(&text, "maybe: "), differs);
    assert!(text.contains("8 known, 0 outdated"), "{text}");
    let (text, code) = with(&["--known", "sure.txt"])?;
    assert_eq!(code, Some(1), "{text}");
    assert_eq!(starts(&text, "differ: ").len(), 1, "{text}");
    Ok(())
}

#[test]
fn a_column_without_a_type_says_why() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("guessed");
    let (text, _) = lint(&folder, &["--sql", "schema.sql", "--rust", "rust"])?;
    for why in [
        "has a rule of its own, and the linter found no field for it in Order",
        "has a rule of its own, and the linter found no Rust type for its table",
        "takes any text, and the linter found no rule for Order.note",
        "Order.phase holds OrderPhase, which has a rule",
        "Order.size has a type without a rule",
    ] {
        assert!(text.contains(why), "{why}\n{text}");
    }
    let folder = folder.join("others");
    let (text, _) = lint(&folder, &["--sql", "schema.sql", "--rust", "rust"])?;
    for why in [
        "Order.role holds Role, which has a rule",
        "Order.title holds Title, which takes any text too",
        "Order.body holds Body, ",
    ] {
        assert!(text.contains(why), "{why}\n{text}");
    }
    Ok(())
}

/// The names of a field, of its struct or of another table are no reason to guess.
#[test]
fn names_of_others_lead_to_no_type() -> anyhow::Result<()> {
    let folder = PathBuf::from(FIXTURES).with_file_name("guessed/others");
    let cases = [
        ("go", vec![]),
        ("typescript", vec![]),
        ("rust", vec!["match: orders.status and OrderStatus"]),
    ];
    for (language, expected) in cases {
        let code = format!("--{language}");
        let arguments = [
            "--verbose",
            "--maybe",
            "--sql",
            "schema.sql",
            &code,
            language,
        ];
        let (text, _) = lint(&folder, &arguments)?;
        let is_pair = |line: &&str| line.starts_with("match: ") || line.starts_with("maybe: ");
        let pairs: Vec<_> = text.lines().filter(is_pair).collect();
        assert_eq!(pairs, expected, "{text}");
    }
    Ok(())
}
