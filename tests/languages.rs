//! One database, with types in the other languages.

use std::process::Command;

fn run(arguments: &[&str]) -> anyhow::Result<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/languages"
        ))
        .args(["--sql", "schema.sql", "--verbose"])
        .args(arguments)
        .output()?;
    Ok(String::from_utf8(output.stdout)? + &String::from_utf8(output.stderr)?)
}

/// The files have the complete output, with the reason for everything that is not checked.
#[test]
fn types_of_other_languages_are_compared() -> anyhow::Result<()> {
    for language in ["go", "typescript", "java", "kotlin", "python"] {
        let output = run(&[&format!("--{language}"), language])?;
        let expected = format!(
            "{}/tests/fixtures/languages/{language}.txt",
            env!("CARGO_MANIFEST_DIR")
        );
        assert_eq!(output, std::fs::read_to_string(expected)?, "{language}");
    }
    Ok(())
}

#[test]
fn only_one_language_is_read_at_a_time() -> anyhow::Result<()> {
    assert!(run(&["--go", "go", "--typescript", "typescript"])?.contains("cannot be used with"));
    assert!(run(&[])?.contains("required arguments were not provided"));
    Ok(())
}

/// The lines with a result, and the whole output.
fn models(folder: &str, schema: &str, code: &[&str]) -> anyhow::Result<(String, String)> {
    let folder = format!("{}/tests/fixtures/{folder}", env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(folder)
        .args(["--verbose", "--maybe", "--sql", schema, "--python"])
        .args(code)
        .output()?;
    let text = String::from_utf8(output.stdout)?;
    let is_said = |line: &&str| {
        let starts = [
            "match",
            "partly",
            "differ",
            "missing",
            "not checked",
            "maybe",
        ];
        starts.iter().any(|start| line.starts_with(start))
    };
    let lines: Vec<_> = text.lines().filter(is_said).collect();
    Ok((lines.join("\n") + "\n", text))
}

/// The first schema is the one that Django makes, and the second one was changed by hand.
#[test]
fn models_of_django_have_the_columns_that_django_makes() -> anyhow::Result<()> {
    let code = ["shop", "billing"];
    let (lines, text) = models("django", "schema.sql", &code)?;
    assert_eq!(lines, "\n", "{text}");
    // The linter found the fields, also those of the abstract base.
    for column in [
        "store_order.note",
        "billing_invoice.state",
        "store_gift.text",
    ] {
        assert!(text.contains(&format!("unnamed: {column} ")), "{text}");
    }
    assert!(!text.contains("found no Python type"), "{text}");
    let (lines, text) = models("django", "drift.sql", &["shop", "billing", "queries"])?;
    assert_eq!(lines, include_str!("fixtures/django/drift.txt"), "{text}");
    let (lines, text) = models("django", "cases.sql", &["cases"])?;
    assert_eq!(lines, include_str!("fixtures/django/cases.txt"), "{text}");
    Ok(())
}

/// The first schema is the one that SQLModel makes, and the second one was changed by hand.
#[test]
fn models_of_sqlmodel_have_the_columns_that_sqlmodel_makes() -> anyhow::Result<()> {
    let (lines, text) = models("sqlmodel", "schema.sql", &["shop"])?;
    let same = "match: state and State\nmatch: written_state and written_state\n\
                match: shoporder.kind and Kind by name\n";
    assert_eq!(lines, same, "{text}");
    assert!(!text.contains("found no Python type"), "{text}");
    let (lines, text) = models("sqlmodel", "drift.sql", &["shop"])?;
    assert_eq!(lines, include_str!("fixtures/sqlmodel/drift.txt"), "{text}");
    Ok(())
}

/// Columns from mixins, from classes that share a table, and all ways to store an enum.
#[test]
fn columns_of_sqlalchemy_say_what_the_database_gets() -> anyhow::Result<()> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/python");
    let lint = |code: &[&str]| -> anyhow::Result<String> {
        let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(folder)
            .args(["--sql", "schema.sql", "--verbose", "--python"])
            .args(code)
            .output()?;
        Ok(String::from_utf8(output.stdout)?)
    };
    let text = lint(&["app", "other"])?;
    let is_line = |line: &&str| line.starts_with(char::is_alphabetic);
    let lines: Vec<_> = text.lines().filter(is_line).collect();
    let expected = std::fs::read_to_string(format!("{folder}/app.txt"))?;
    assert_eq!(lines.join("\n") + "\n", expected, "{text}");
    // What people write in other ways.
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(folder)
        .args(["--sql", "more.sql", "--verbose", "--python", "more"])
        .output()?;
    let text = String::from_utf8(output.stdout)?;
    let is_said = |line: &&str| {
        let starts = ["match", "differ", "missing", "not checked"];
        starts.iter().any(|start| line.starts_with(start))
    };
    let lines: Vec<_> = text.lines().filter(is_said).collect();
    let expected = std::fs::read_to_string(format!("{folder}/more.txt"))?;
    assert_eq!(lines.join("\n") + "\n", expected, "{text}");
    // The map of the base class makes SQLAlchemy store the values.
    let text = lint(&["mapped.py", "mapped_api.py"])?;
    assert!(!text.contains("differ: mood"), "{text}");
    assert!(
        text.contains("match: pets.own and Mood by name or value\n"),
        "{text}"
    );
    Ok(())
}

/// Every way to give a column another name than its field.
#[test]
fn tags_and_decorators_name_the_column() -> anyhow::Result<()> {
    let of = |language: &str, tables: &[&str]| -> anyhow::Result<()> {
        let folder = format!("names/{language}");
        let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/languages"
            ))
            .args(["--sql", "names/schema.sql", "--verbose"])
            .args([&format!("--{language}"), &folder])
            .output()?;
        let output = String::from_utf8(output.stdout)?;
        let lines = output.lines().filter(|line| {
            let is_own = tables.iter().any(|table| {
                line.contains(&format!(" {table}.")) || line.contains(&format!(" {table} "))
            });
            is_own || line.contains("cannot read this")
        });
        let lines: Vec<_> = lines
            .filter(|line| line.starts_with(char::is_alphabetic))
            .collect();
        let expected = std::fs::read_to_string(format!(
            "{}/tests/fixtures/languages/names/{language}.txt",
            env!("CARGO_MANIFEST_DIR")
        ))?;
        assert_eq!(lines.join("\n") + "\n", expected, "{output}");
        Ok(())
    };
    of("go", &["bun_rows", "gorm_rows", "boils", "tagged_orders"])?;
    of(
        "typescript",
        &[
            "typeorm_rows",
            "mikro_rows",
            "kysely_rows",
            "drizzle_rows",
            "prismathing",
            "prisma_owners",
            "prisma_size",
            "zod_orders",
        ],
    )
}
