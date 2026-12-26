use std::path::Path;
use std::process::Command;

fn run(fixture: &str, sql: &str) -> anyhow::Result<(bool, String)> {
    let folder = Path::new("tests/fixtures").join(fixture);
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--sql")
        .arg(folder.join(sql))
        .arg("--rust")
        .arg(&folder)
        .arg("--verbose")
        .output()?;
    let text = String::from_utf8(output.stdout)?;
    Ok((output.status.success(), text))
}

const MATCHES: &str = "\
match: app.digest and Digest
match: app.field_key and FieldKey
match: app.message_id and MessageId
match: app.mood and Mood
match: app.order_code and OrderCode
match: app.page_no and PageNo
match: app.positive and Positive
match: app.role and Role
match: app.store_name and StoreName
match: app.title and Title
left out: app.items: a rule over starts, ends (PLACE)
left out: app.items.ends: a rule about this kind of value (PLACE)
left out: app.items.roles: a rule about a list (PLACE)
10 match, 0 differ, 0 missing, 0 unnamed, 0 not checked. 3 rules are left out.
";

/// Both files describe the same tables, with other line numbers.
fn without_lines(output: &str) -> String {
    let lines = output
        .lines()
        .map(|line| match line.rsplit_once(" (tests/") {
            Some((start, _)) => format!("{start} (PLACE)\n"),
            None => format!("{line}\n"),
        });
    lines.collect()
}

#[test]
fn types_with_the_same_name_and_rule_match() -> anyhow::Result<()> {
    let (success, output) = run("match", "types.sql")?;
    assert_eq!(
        (success, without_lines(&output)),
        (true, MATCHES.to_owned())
    );
    Ok(())
}

#[test]
fn the_output_of_pg_dump_can_be_read() -> anyhow::Result<()> {
    let (success, output) = run("match", "dump.sql")?;
    assert_eq!(
        (success, without_lines(&output)),
        (true, MATCHES.to_owned())
    );
    Ok(())
}

#[test]
fn every_kind_of_miss_is_shown_with_its_place() -> anyhow::Result<()> {
    let (success, output) = run("miss", "types.sql")?;
    assert!(!success);
    let expected = [
        "differ: app.name and Name accept different values",
        "2 | pub struct Name(String);\n  |            ^^^^ the Rust type",
        "= longest text: SQL allows 64, Rust allows 63",
        "= characters: only SQL allows `-` (1 character)",
        "differ: app.color and Color accept different values",
        "= value: only SQL has `green`",
        "= value: only Rust has `blue`",
        "missing: the SQL type app.nickname has no Rust type",
        "^^^^^^^^^^^^ there is no Rust type Nickname",
        "unnamed: app.items.name needs a type of its own",
        "this column adds a rule to app.name",
        "unnamed: app.items.note needs a type of its own",
        "this column takes any text",
        "unnamed: app.items.code needs a type of its own",
        "this column has a rule of its own",
        "not checked: cannot read the rule of the SQL type app.lower",
        "not checked: cannot read the rule of the Rust type Changing",
        "cannot tell if this changes the text",
        "not checked: cannot read the rule of the Rust type Reader",
        "not checked: cannot read a change of a table",
        "differ: app.version and Version accept different values",
        "= numbers: SQL allows -1, 1 to 2147483647, Rust allows 0 to 4294967295",
        "= example: only SQL accepts -1",
        "= example: only Rust accepts 0",
        "= number of bytes: SQL allows 16, 32, Rust allows 32",
        "= SQL holds a number, Rust holds a text",
        "missing: the SQL type app.amount has no Rust type",
        "cannot read how this type checks its value",
        "unnamed: app.items.stock needs a type of its own",
        "unnamed: app.items.tags needs a type of its own",
        "left out: app.items: a rule over starts, ends (tests/fixtures/miss/types.sql:",
        "left out: app.items.starts: a rule about this kind of value",
        "left out: app.items.tags: a rule about a list",
        "0 match, 5 differ, 2 missing, 5 unnamed, 5 not checked. 3 rules are left out.",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    // A foreign key repeats a value that is checked elsewhere.
    assert!(!output.contains("app.items.owner"), "{output}");
    Ok(())
}
