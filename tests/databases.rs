//! MySQL 8.4 and SQLite 3.54 gave the same answers for these rules.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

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
    ];
    for (database, column) in cases {
        assert!(values(database, column)?.is_err(), "{column}");
    }
    Ok(())
}

/// The databases have the same columns and rules after these files.
#[test]
fn migrations_of_other_databases_are_followed() -> anyhow::Result<()> {
    for name in ["mysql", "sqlite"] {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/databases");
        let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(folder)
            .args([
                "--database",
                name,
                "--migrations",
                name,
                "--rust",
                "src",
                "--verbose",
            ])
            .output()?;
        let output = String::from_utf8(output.stdout)?;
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
        // A partition is left out, it has the rules of its table. CockroachDB adds a hidden key.
        for item in names
            .into_iter()
            .filter(|name| !name.starts_with("parts_1.") && !name.ends_with(".rowid"))
        {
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
