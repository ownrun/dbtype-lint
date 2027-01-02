//! MySQL 8.4 and SQLite 3.54 gave the same answers for these rules.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use anyhow::Context as _;
use common::lint;
use dbtype_lint::Values;
use dbtype_lint::sql::Schema;
use dbtype_lint::sql::database::Database::{self, Cockroach, Mariadb, Mysql, Postgres, Sqlite};
use dbtype_lint::sql::migrations::Migrations;
use dbtype_lint::values::rule::{Rule, first_difference};

fn values(database: Database, column: &str) -> anyhow::Result<Result<Values, String>> {
    let mut schema = Schema {
        database,
        ..Schema::default()
    };
    let path: Arc<Path> = Arc::from(Path::new("t.sql"));
    schema.read(&path, &format!("CREATE TABLE t ({column})"));
    let item = schema.items.get("t.v");
    let item =
        item.ok_or_else(|| anyhow::anyhow!("cannot read {column}: {:?}", schema.findings))?;
    Ok(schema.values(item).map_err(|err| err.what))
}

#[test]
fn texts_are_read_like_the_database_does() -> anyhow::Result<()> {
    let cases: &[(Database, &str, &[&str], &[&str])] = &[
        (Sqlite, "v VARCHAR(3)", &["", "abcd"], &[]),
        (
            Sqlite,
            "[v] TEXT CHECK (`v` IN (\"a\", 'b'))",
            &["a", "b"],
            &["A", ""],
        ),
        (Sqlite, "v TEXT CHECK (v LIKE 'a%')", &["ab", "AB"], &["b"]),
        (Sqlite, "v TEXT CHECK (v LIKE 'É%')", &["Éa"], &["é", "E"]),
        (
            Sqlite,
            "v TEXT CHECK (v GLOB '[A-Z]*')",
            &["Ab", "B"],
            &["ab", ""],
        ),
        (
            Sqlite,
            "v TEXT CHECK (v GLOB '*[0-9]*')",
            &["a1", "1"],
            &["a", ""],
        ),
        (
            Sqlite,
            "v TEXT CHECK (v NOT GLOB '*[^a-z]*')",
            &["", "ab"],
            &["a1", "a\n"],
        ),
        (
            Sqlite,
            "v TEXT CHECK (v GLOB '[]a]?')",
            &["]b", "ab"],
            &["b]", "a"],
        ),
        (Sqlite, "v TEXT CHECK (v GLOB 'a.b')", &["a.b"], &["aXb"]),
        (Sqlite, "v TEXT CHECK (v ISNULL OR v = 'x')", &["x"], &["y"]),
        (
            Sqlite,
            "v TEXT CHECK (typeof(v) = 'text' AND v <> '')",
            &["a"],
            &[""],
        ),
        (
            Sqlite,
            "v TEXT CHECK (length(trim(v)) > 0)",
            &["\t", " a"],
            &["", "  "],
        ),
        (Mysql, "v VARCHAR(3)", &["", "abc"], &["abcd"]),
        (
            Mysql,
            "v ENUM('new', 'it''s')",
            &["new", "it's"],
            &["", "x"],
        ),
        (
            Mysql,
            "`v` TEXT CHECK ((`v` IN (_utf8mb4'a', _utf8mb4\"b\")))",
            &["a", "b"],
            &["c"],
        ),
        (Mysql, "v TEXT CHECK (v <> '')", &["a", " "], &[""]),
        (
            Mysql,
            "v TEXT COLLATE utf8mb4_general_ci CHECK (v <> '')",
            &["a", "\t"],
            &["", " "],
        ),
        (
            Mysql,
            "v TEXT COLLATE utf8mb4_bin CHECK (v LIKE 'a%')",
            &["ab"],
            &["Ab", "b"],
        ),
        (Mysql, "v TEXT CHECK (length(v) > 0)", &["é"], &[""]),
        (
            Mariadb,
            "v TEXT COLLATE utf8mb4_bin CHECK (!(v like 'b%') and !(v like 'c%'))",
            &["a"],
            &["b", "cc"],
        ),
        (
            Mysql,
            "v TEXT CHECK (v = 'a') NOT ENFORCED",
            &["a", "b"],
            &[],
        ),
    ];
    for (database, column, accepted, refused) in cases {
        let Ok(Values::Text(rule)) = values(*database, column)? else {
            anyhow::bail!("{column} is no text");
        };
        accepted
            .iter()
            .for_each(|text| assert!(rule.accepts(text), "{column}: {text:?}"));
        refused
            .iter()
            .for_each(|text| assert!(!rule.accepts(text), "{column}: {text:?}"));
    }
    Ok(())
}

#[test]
fn numbers_have_the_size_that_the_database_gives_them() -> anyhow::Result<()> {
    let cases = [
        (Sqlite, "v INTEGER", i64::MIN.into(), i64::MAX.into()),
        (
            Sqlite,
            "v UNSIGNED BIG INT",
            i64::MIN.into(),
            i64::MAX.into(),
        ),
        (Sqlite, "v TINYINT CHECK (v BETWEEN 1 AND 300)", 1, 300),
        (Mysql, "v TINYINT(1)", -128, 127),
        (Mysql, "v TINYINT UNSIGNED", 0, 255),
        (Mysql, "v MEDIUMINT", -8_388_608, 8_388_607),
        (Mysql, "v BIGINT UNSIGNED CHECK (v > 0)", 1, u64::MAX.into()),
        (Mysql, "v INT CHECK (`v` between -(5) and -(1))", -5, -1),
        (Postgres, "v bigserial", i64::MIN.into(), i64::MAX.into()),
        (Postgres, "v smallserial", i16::MIN.into(), i16::MAX.into()),
        (Cockroach, "v serial", i64::MIN.into(), i64::MAX.into()),
    ];
    for (database, column, first, last) in cases {
        let Ok(Values::Number(amounts)) = values(database, column)? else {
            anyhow::bail!("{column} is no number");
        };
        assert_eq!(
            (amounts.first(), amounts.last()),
            (Some(first), Some(last)),
            "{column}"
        );
    }
    Ok(())
}

#[test]
fn rules_that_ignore_capitals_or_need_more_are_not_guessed() -> anyhow::Result<()> {
    let cases = [
        (Sqlite, "v TEXT COLLATE NOCASE CHECK (v <> 'a')"),
        (Sqlite, "v TEXT CHECK (v GLOB '*')"),
        (Sqlite, "v TEXT CHECK (v REGEXP '^a')"),
        (Mysql, "v TEXT CHECK (v <> 'a')"),
        (Mysql, "v TEXT CHECK (v LIKE 'a%')"),
        (Mysql, "v TEXT CHECK (length(v) <= 2)"),
        (
            Mysql,
            "v TEXT COLLATE utf8mb4_general_ci CHECK (v REGEXP '^[a-z]+$')",
        ),
        (Mysql, "v CHAR(2)"),
        (Mysql, "v TINYTEXT"),
        (Mysql, "v INT CHECK (NOT v)"),
        (Mariadb, "v INT CHECK (`v` MOD 2 = 0)"),
        (Cockroach, "v serial_kind"),
        (Postgres, "v extensions.citext CHECK (v <> 'a')"),
        (
            Postgres,
            "v TEXT CHECK (NOT (v LIKE ANY (ARRAY['a%', 'b%'])))",
        ),
        (Postgres, "v INTEGER CHECK (NOT (v % 2 = 0 OR v * 2 = 6))"),
    ];
    for (database, column) in cases {
        assert!(values(database, column)?.is_err(), "{column}");
    }
    Ok(())
}

#[test]
fn comments_in_double_quotes_are_read() {
    let first = r#"CREATE TABLE t (id int COMMENT "a, b", v varchar(5) COMMENT "it's ""v""")
        ENGINE=InnoDB COMMENT="all";"#;
    let second = r#"ALTER TABLE t MODIFY v varchar(9) COMMENT "longer", COMMENT="none";
        ALTER TABLE t ADD (w int COMMENT "a, b)", x int COMMENT "x");
        ALTER TABLE t DROP COLUMN id, COMMENT "drop column v";"#;
    for database in [Mysql, Mariadb] {
        let shown = |text: &dyn Fn(&str) -> String| {
            let mut migrations = Migrations::new(database);
            for (name, sql) in [("1.sql", first), ("2.sql", second)] {
                migrations.read(&Arc::from(Path::new(name)), &text(sql));
            }
            let mut schema = Schema {
                database,
                ..Schema::default()
            };
            migrations.finish(&mut schema);
            assert!(schema.findings.is_empty(), "{:?}", schema.findings);
            shown(&schema)
        };
        let found = shown(&str::to_owned);
        let names: Vec<_> = found.keys().collect();
        assert_eq!(names, ["t.v", "t.w", "t.x"]);
        // The same as without any comment.
        let plain = |sql: &str| {
            let mut parts = sql.split('"').step_by(2).collect::<Vec<_>>().concat();
            for word in [", COMMENT=", ", COMMENT ", "COMMENT=", "COMMENT "] {
                parts = parts.replace(word, "");
            }
            parts
        };
        assert_eq!(found, shown(&plain));
    }
}

/// Code can fill in a value there, and only a text in single quotes is one of the column.
#[test]
fn a_column_with_the_name_comment_is_no_comment() -> anyhow::Result<()> {
    for database in [Mysql, Mariadb] {
        let sql = r#"UPDATE t SET comment = "%s""#;
        let tokens = database
            .tokens(sql)
            .map_err(|(_, err)| anyhow::anyhow!(err))?;
        assert_eq!(database.parse(&tokens)?.to_string(), sql);
    }
    Ok(())
}

/// The databases have the same columns and rules after these files.
#[test]
fn migrations_of_other_databases_are_followed() -> anyhow::Result<()> {
    for name in ["mysql", "sqlite"] {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/databases");
        let arguments = [
            "--database",
            name,
            "--migrations",
            name,
            "--rust",
            "src",
            "--verbose",
        ];
        let (_, output) = lint("databases", &arguments)?;
        let lines = output.lines().filter(|line| {
            let starts = [
                "match:",
                "left out:",
                "differ:",
                "not checked:",
                "unnamed:",
                "  = ",
            ];
            starts.iter().any(|start| line.starts_with(start))
        });
        let lines: String = lines.map(|line| format!("{line}\n")).collect();
        let expected = std::fs::read_to_string(format!("{folder}/{name}.txt"))?;
        assert_eq!(lines, expected, "{name}");
    }
    Ok(())
}

/// What the linter makes of each column, type and rule.
/// A type of the project wins over one of PostgreSQL or an extension with a similar name.
#[test]
fn own_types_keep_their_rules() -> anyhow::Result<()> {
    for (create, ty) in [
        (
            "CREATE DOMAIN app.citext AS text CHECK (VALUE IN ('a'))",
            "app.citext",
        ),
        ("CREATE TYPE \"Serial\" AS ENUM ('a')", "\"Serial\""),
    ] {
        for database in [Postgres, Cockroach] {
            let mut schema = Schema {
                database,
                ..Schema::default()
            };
            let text = format!("{create}; CREATE TABLE t (v {ty} NOT NULL)");
            schema.read(&Arc::from(Path::new("t.sql")), &text);
            let item = schema.items.get("t.v").context("no column")?;
            let values = schema
                .values(item)
                .map_err(|err| anyhow::anyhow!(err.what))?;
            assert!(
                matches!(&values, Values::Text(rule) if rule.accepts("a") && !rule.accepts("b"))
            );
        }
    }
    Ok(())
}

/// The type with the same name in another schema is not in the files.
#[test]
fn a_type_does_not_build_on_itself() -> anyhow::Result<()> {
    for name in ["citext", "email"] {
        let mut schema = Schema::default();
        let text = format!("CREATE DOMAIN app.{name} AS {name}; CREATE TABLE t (v app.{name})");
        schema.read(&Arc::from(Path::new("t.sql")), &text);
        let item = schema.items.get("t.v").context("no column")?;
        assert!(schema.values(item).is_err(), "{name}");
    }
    Ok(())
}

/// Behind `NOT`, each pair is a rule with an `OR`.
#[test]
fn a_long_rule_behind_not_is_read() -> anyhow::Result<()> {
    let rule = |count: usize| {
        let pairs = (0..count).map(|at| format!("(v LIKE 'a{at}.%' AND v LIKE '%b{at}')"));
        let pairs: Vec<_> = pairs.collect();
        format!("v text CHECK (NOT ({}))", pairs.join(" OR "))
    };
    let Ok(Values::Text(all)) = values(Postgres, &rule(50))? else {
        anyhow::bail!("not read");
    };
    assert!(all.accepts("a7.b8") && !all.accepts("a7.b7"));
    assert!(values(Postgres, &rule(150))?.is_err());
    Ok(())
}

/// Each rule with an `OR` can double the cases, but most of them hold no text.
#[test]
fn many_rules_on_one_text_stay_small() -> anyhow::Result<()> {
    let rules = |count: u8, rule: &dyn Fn(char) -> String| {
        let letters = (0..count).map(|at| char::from(b'a' + at));
        let all: Vec<_> = letters.map(|c| format!("CHECK ({})", rule(c))).collect();
        format!("v text {}", all.join(" "))
    };
    let or_empty = rules(24, &|c| format!("v = '' OR v NOT LIKE '%{c}%'"));
    let Ok(Values::Text(rule)) = values(Postgres, &or_empty)? else {
        anyhow::bail!("not read");
    };
    assert!(rule.accepts("") && rule.accepts("yz") && !rule.accepts("yx"));
    // Here no case is empty.
    let free = rules(24, &|c| format!("v NOT LIKE '{c}%' OR v LIKE '%z'"));
    let Ok(Values::Text(rule)) = values(Postgres, &free)? else {
        anyhow::bail!("not read");
    };
    for (text, is_accepted) in [("", true), ("yy", true), ("xz", true), ("xy", false)] {
        assert_eq!(rule.accepts(text), is_accepted, "{text}");
    }
    let short = rule.and(&Rule::length(0, Some(1)));
    assert_eq!(first_difference(&rule, &rule.and(&rule)), Ok(None));
    assert_eq!(
        first_difference(&short, &rule).map(|found| found.map(|(_, count)| count)),
        Ok(Some(2))
    );
    Ok(())
}

/// A word that another rule refuses can still fit: the length can be in bytes, and the database can
/// ignore capitals.
#[test]
fn words_that_other_rules_refuse_are_not_guessed() -> anyhow::Result<()> {
    let arguments = ["--database", "mysql", "--sql", "words.sql"];
    let arguments = [&arguments[..], &["--rust", "words.rs", "--verbose"]].concat();
    let (_, text) = lint("words", &arguments)?;
    for column in ["same", "more", "code_more", "capitals"] {
        let start = format!("not checked: cannot compare words.{column}:");
        assert!(text.contains(&start), "{column}: {text}");
    }
    assert!(text.contains("partly: words.code_same accepts"), "{text}");
    assert!(text.contains("only the capitals differ"), "{text}");
    Ok(())
}

/// `IN` takes a word with other capitals, but only as far as the other rules do.
#[test]
fn words_with_other_capitals_can_fit() -> anyhow::Result<()> {
    let arguments = ["--database", "sqlite", "--sql", "nocase.sql"];
    let arguments = [&arguments[..], &["--rust", "nocase.rs", "--verbose"]].concat();
    let (_, text) = lint("words", &arguments)?;
    for expected in [
        "not checked: cannot compare codes.large: only the capitals differ",
        "differ: codes.fewer and Fewer accept different values",
        "not checked: cannot compare codes.twice: only the capitals differ",
        "= value: only SQL has `ABC`, `DEF`",
        "differ: codes.refused and Small accept different values",
        "differ: the default of codes.pattern breaks its own rule",
        "differ: the default of codes.accent breaks its own rule",
        "match: codes.fine and Small",
        "differ: the default of codes.wrong breaks its own rule",
        "differ: the default of codes.exact breaks its own rule",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains("the default of codes.fine"), "{text}");
    assert!(!text.contains("the default of codes.twice"), "{text}");
    assert!(!text.contains("differ: codes.counted"), "{text}");
    let arguments = ["--database", "mysql", "--sql", "stored.sql"];
    let arguments = [&arguments[..], &["--rust", "stored.rs", "--verbose"]].concat();
    let (_, text) = lint("words", &arguments)?;
    for expected in [
        "match: tasks.state and State",
        "partly: tasks.year accepts all that Year accepts",
        "tasks.state can never hold `OLD`",
        "1 match, 1 partly, 1 differ, 0 missing, 0 unnamed, 0 not checked",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    Ok(())
}

/// Whether `é` is `e` depends on the collation, so nothing is said about words that only differ so.
#[test]
fn words_with_other_accents_can_fit() -> anyhow::Result<()> {
    let arguments = ["--database", "mysql", "--sql", "accents.sql"];
    let arguments = [&arguments[..], &["--rust", "accents.rs", "--verbose"]].concat();
    let (_, text) = lint("words", &arguments)?;
    for expected in [
        "not checked: cannot compare places.same: only letters such as `é` differ",
        "differ: places.fewer and Fewer accept different values",
        "= value: only SQL has `bar`\n",
        "differ: places.other and Other accept different values",
        "differ: the default of places.other breaks its own rule",
        "differ: places.exact and Exact accept different values",
        "differ: the default of places.exact breaks its own rule",
        "places.same can never hold `bar`",
        "not checked: cannot compare places.both_lists: only letters such as `é` differ",
        // Not `partly`, as the database can also refuse `cafe`.
        "not checked: cannot compare places.half: only letters such as `é` differ",
        "places.slug can never hold `expired`",
        "differ: the default of places.no_number breaks its own rule",
        // Without an accent, so the collation of MySQL 8 is certain. It counts spaces at the end.
        "places.country can never hold `EU`",
        "places.short can never hold `CHE`",
        // The enum keeps its own spelling, and the `CHECK` takes it.
        "match: places.state and State",
        "not checked: cannot compare places.place: cannot read its rule",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    for wrong in [
        "the default of places.same",
        "can never hold `strasse`",
        "can never hold `café`",
        "the default of places.both_lists",
        "the default of places.spaces",
        "the default of places.number",
        "can never hold `wait...`",
    ] {
        assert!(!text.contains(wrong), "{wrong}: {text}");
    }
    Ok(())
}

/// Each `if` is another way through the function. A copy of the rest for each took gigabytes.
#[test]
fn a_very_long_function_is_read() -> anyhow::Result<()> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ifs");
    std::fs::create_dir_all(&folder)?;
    for (count, expected) in [(900, "match: a.v and W"), (5000, "too many ways through")] {
        let words: Vec<_> = (0..count).map(|at| format!("w{at}")).collect();
        let sql = format!(
            "CREATE TABLE a (v text CHECK (v NOT IN ('{}')))",
            words.join("', '")
        );
        let checks = words.iter();
        let checks = checks
            .map(|word| format!("if s == \"{word}\" {{ return \"\", errors.New(\"no\") }}\n"));
        let checks: String = checks.collect();
        let code = "package a\ntype A struct { V W `db:\"v\"` }\ntype W string\n";
        let code =
            format!("{code}func NewW(s string) (W, error) {{\n{checks}return W(s), nil\n}}\n");
        std::fs::write(folder.join("a.sql"), sql)?;
        std::fs::write(folder.join("a.go"), code)?;
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(&folder)
            .args(["--sql", "a.sql", "--go", "a.go", "--verbose"])
            .output()?;
        let text = String::from_utf8(output.stdout)?;
        assert!(text.contains(expected), "{expected}: {text}");
    }
    Ok(())
}

/// A generated rule can have thousands of parts.
#[test]
fn a_very_long_rule_is_read() -> anyhow::Result<()> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("long");
    std::fs::create_dir_all(&folder)?;
    let parts: Vec<_> = (0..20_000).map(|at| format!("v = {at}")).collect();
    let rule = parts.join(" OR ");
    let sql = format!("CREATE TABLE t (v integer DEFAULT -1 CHECK ({rule}))");
    std::fs::write(folder.join("t.sql"), sql)?;
    std::fs::write(folder.join("lib.rs"), "")?;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(&folder)
        .args(["--sql", "t.sql", "--rust", "lib.rs"])
        .output()?;
    let text = String::from_utf8(output.stdout)?;
    assert!(text.contains("the default of t.v breaks"), "{text}");
    Ok(())
}

/// SQLite 3.54 takes the first four tables and refuses the others.
#[test]
fn sqlite_needs_no_comma_between_two_rules() {
    let all = "CHECK (v IN ('a', 'b'))";
    for (rules, is_read) in [
        (
            format!(", UNIQUE (id) FOREIGN KEY (id) REFERENCES u (id) ON DELETE CASCADE {all}"),
            true,
        ),
        (
            format!(", CONSTRAINT one UNIQUE (id) CONSTRAINT two {all}"),
            true,
        ),
        (format!(", {all} PRIMARY KEY (id), UNIQUE (v)"), true),
        (
            format!(", FOREIGN KEY (id) REFERENCES u {all} UNIQUE (id)"),
            true,
        ),
        (format!(" FOREIGN KEY (id) REFERENCES u (id), {all}"), false),
        (format!(", UNIQUE (id) w text, {all}"), false),
    ] {
        let text =
            format!("CREATE TABLE t (id integer, \"check\" text UNIQUE, v text NOT NULL{rules});");
        let mut schema = Schema {
            database: Sqlite,
            ..Schema::default()
        };
        schema.read(&Arc::from(Path::new("t.sql")), &text);
        assert_eq!(schema.findings.is_empty(), is_read, "{text}");
        let checks = schema.items.get("t.v").map(|item| item.checks.len());
        assert_eq!(checks, is_read.then_some(1), "{text}");
    }
}

/// A partition with a rule of its own stays, and one whose whole table is not in the dump.
#[test]
fn only_partitions_without_own_rules_are_left_out() {
    let whole = "CREATE TABLE logs (id integer, level text NOT NULL) PARTITION BY LIST (id);";
    let attach = "ALTER TABLE ONLY logs ATTACH PARTITION old.logs FOR VALUES IN (1);";
    let own = "CREATE TABLE old.logs (id integer, level text NOT NULL CHECK (level = 'a'));";
    let plain = "CREATE TABLE old.logs (id integer, level text NOT NULL);";
    let maybe = "CREATE TABLE old.logs (id integer, level text);";
    let below = "CREATE TABLE logs_1 (id integer, level text NOT NULL);\
                 ALTER TABLE ONLY old.logs ATTACH PARTITION logs_1 FOR VALUES IN (1);";
    // `pg_dump` writes a rule that is `NOT VALID` like this.
    let late = "ALTER TABLE old.logs ADD CONSTRAINT own CHECK (level = 'a') NOT VALID;";
    for (text, is_there) in [
        (format!("{whole}{own}{attach}"), true),
        (format!("{whole}{maybe}{attach}"), true),
        (format!("{plain}{attach}"), true),
        (format!("{whole}{plain}{attach}{late}"), true),
        (format!("{whole}{plain}{attach}"), false),
        (format!("{whole}{plain}{attach}{below}"), false),
    ] {
        let mut schema = Schema::default();
        schema.read(&Arc::from(Path::new("1.sql")), &text);
        schema.leave_out_partitions();
        assert_eq!(
            schema.items.contains_key("old.logs.level"),
            is_there,
            "{text}"
        );
        assert!(!schema.items.contains_key("logs_1.level"), "{text}");
        assert_eq!(
            schema.items.contains_key("logs.level"),
            text.contains(whole)
        );
    }
}

/// Each file comes from a real dump.
#[test]
fn dumps_say_the_same_as_the_first_statements() {
    let of = |database, text: &str| {
        let mut schema = Schema {
            database,
            ..Schema::default()
        };
        schema.read(&Arc::from(Path::new("t.sql")), text);
        schema.leave_out_partitions();
        assert!(schema.findings.is_empty(), "{:?}", schema.findings);
        schema
    };
    let json = "CREATE TABLE `t` (`Data` longtext CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL \
                CHECK (json_valid(`Data`)))";
    let first = of(Mariadb, "CREATE TABLE t (Data json DEFAULT NULL)");
    assert_eq!(shown(&of(Mariadb, json)), shown(&first));

    let dump = "CREATE TABLE public.logs (at date NOT NULL, level text, \
                CONSTRAINT logs_check CHECK ((level <> ''::text))) PARTITION BY RANGE (at);\n\
                CREATE TABLE public.logs_1 (at date NOT NULL, level text, \
                CONSTRAINT logs_check CHECK ((level <> ''::text)));\n\
                ALTER TABLE ONLY public.logs ATTACH PARTITION public.logs_1 \
                FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');";
    let names: Vec<_> = shown(&of(Postgres, dump)).into_keys().collect();
    assert_eq!(names, ["logs.at", "logs.level"]);
}

fn shown(schema: &Schema) -> BTreeMap<String, String> {
    let items = schema.items.iter().map(|(name, item)| {
        let values = schema.values(item).map_err(|err| err.what);
        let rules = item.checks.len();
        // `pg_dump` writes every schema.
        let name = name.strip_prefix("public.").unwrap_or(name);
        let null = item.takes_null;
        (
            name.to_owned(),
            format!("{values:?}, {rules} rules, NULL: {null:?}"),
        )
    });
    items.collect()
}

/// `run.sh` there runs the migrations in PostgreSQL 17, MySQL 8.4, SQLite 3.54, MariaDB 13.1 and
/// CockroachDB 25.4.
#[test]
fn migrations_give_the_schema_of_the_database() -> anyhow::Result<()> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replayed");
    for (database, name) in [
        (Postgres, "postgres"),
        (Mysql, "mysql"),
        (Sqlite, "sqlite"),
        (Mariadb, "mariadb"),
        (Cockroach, "cockroach"),
    ] {
        let new = || Schema {
            database,
            ..Schema::default()
        };
        let mut migrations = Migrations::new(database);
        for file in ["1.sql", "2.sql"] {
            let path: Arc<Path> = Arc::from(folder.join(name).join(file));
            migrations.read(&path, &std::fs::read_to_string(&path)?);
        }
        let mut followed = new();
        migrations.finish(&mut followed);
        let mut real = new();
        let path: Arc<Path> = Arc::from(folder.join(format!("{name}.sql")));
        real.read(&path, &std::fs::read_to_string(&path)?);
        real.leave_out_partitions();

        let mut wrong: Vec<_> = [&followed, &real]
            .iter()
            .flat_map(|schema| &schema.findings)
            .map(|finding| format!("{}: {:?}", finding.title, finding.places.first()))
            .collect();
        let (followed, real) = (shown(&followed), shown(&real));
        let names: BTreeSet<_> = followed.keys().chain(real.keys()).collect();
        // CockroachDB adds a hidden key.
        for item in names.into_iter().filter(|name| !name.ends_with(".rowid")) {
            let (ours, theirs) = (followed.get(item), real.get(item));
            if ours != theirs {
                wrong.push(format!("{item}\n  ours: {ours:?}\n  real: {theirs:?}"));
            }
        }
        assert!(
            real.len() > 5 && wrong.is_empty(),
            "{name}: {}",
            wrong.join("\n")
        );
    }
    Ok(())
}
