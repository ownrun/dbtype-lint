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

/// Reading such a rule doubles the work with each pair.
#[test]
fn a_long_rule_behind_not_is_not_read() -> anyhow::Result<()> {
    let rule = |count: usize| {
        let pairs = (0..count).map(|at| format!("(v LIKE 'a{at}%' AND v LIKE '%b{at}')"));
        let pairs: Vec<_> = pairs.collect();
        format!("v text CHECK (NOT ({}))", pairs.join(" OR "))
    };
    assert!(values(Postgres, &rule(3))?.is_ok());
    assert!(values(Postgres, &rule(30))?.is_err());
    Ok(())
}

/// A partition with a rule of its own stays, and one whose whole table is not in the dump.
#[test]
fn only_partitions_without_own_rules_are_left_out() {
    let whole = "CREATE TABLE logs (id integer, level text NOT NULL) PARTITION BY LIST (id);";
    let attach = "ALTER TABLE ONLY logs ATTACH PARTITION old.logs FOR VALUES IN (1);";
    let own = "CREATE TABLE old.logs (id integer, level text NOT NULL CHECK (level = 'a'));";
    let plain = "CREATE TABLE old.logs (id integer, level text NOT NULL);";
    let maybe = "CREATE TABLE old.logs (id integer, level text);";
    for (text, is_there) in [
        (format!("{whole}{own}{attach}"), true),
        (format!("{whole}{maybe}{attach}"), true),
        (format!("{plain}{attach}"), true),
        (format!("{whole}{plain}{attach}"), false),
    ] {
        let path: Arc<Path> = Arc::from(Path::new("1.sql"));
        let mut read = Schema::default();
        read.read(&path, &text);
        let mut migrations = Migrations::new(Postgres);
        migrations.read(&path, &text);
        let mut followed = Schema::default();
        migrations.finish(&mut followed);
        for schema in [&read, &followed] {
            assert_eq!(
                schema.items.contains_key("old.logs.level"),
                is_there,
                "{text}"
            );
        }
    }
}

/// The old name of a partition is free after `RENAME`.
#[test]
fn a_table_can_take_the_name_of_its_partition() {
    let text = "CREATE TABLE events (id bigint NOT NULL);\
                CREATE TABLE events_new (id bigint NOT NULL) PARTITION BY RANGE (id);\
                ALTER TABLE events_new ATTACH PARTITION events DEFAULT;\
                ALTER TABLE events RENAME TO events_default;\
                ALTER TABLE events_new RENAME TO events;\
                ALTER TABLE events ADD COLUMN note text;";
    let mut migrations = Migrations::new(Postgres);
    migrations.read(&Arc::from(Path::new("1.sql")), text);
    let mut schema = Schema::default();
    migrations.finish(&mut schema);
    let names: Vec<_> = shown(&schema).into_keys().collect();
    assert_eq!(names, ["events.id", "events.note"]);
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

    let path: Arc<Path> = Arc::from(Path::new("1.sql"));
    let mut migrations = Migrations::new(Postgres);
    migrations.read(&path, dump);
    let mut followed = Schema::default();
    migrations.finish(&mut followed);
    let names: Vec<_> = shown(&followed).into_keys().collect();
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
