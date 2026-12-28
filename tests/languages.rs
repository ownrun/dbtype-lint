//! One database, with types in Go and in TypeScript.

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
    for language in ["go", "typescript"] {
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
