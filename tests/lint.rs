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
match: app.event and Event
match: app.field_key and FieldKey
match: app.folder and Folder
match: app.follow_state and FollowState
match: app.host and Host
match: app.key_version and KeyVersion
match: app.link and Link
match: app.maybe_word and MaybeWord
match: app.media_type and MediaType
match: app.message_id and MessageId
match: app.mood and Mood
match: app.old_sort and OldSort
match: app.order_code and OrderCode
match: app.page_no and PageNo
match: app.percent and Percent
match: app.plain_name and PlainName
match: app.positive and Positive
match: app.role and Role
match: app.sealed and Sealed
match: app.sku and Sku
match: app.sort_type and SortType
match: app.store_name and StoreName
match: app.title and Title
partly: app.address accepts all that Address accepts, maybe more: cannot read this result (PLACE)
partly: app.website accepts all that Website accepts, maybe more: cannot find one function parse (PLACE)
left out: app.items: a rule over starts, ends (PLACE)
left out: app.items.ends: a rule about this kind of value (PLACE)
left out: app.items.roles: a rule about a list (PLACE)
24 match, 2 partly, 0 differ, 0 missing, 0 unnamed, 0 not checked, 3 left out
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
        "this changes a text after a check",
        "not checked: cannot read the rule of the Rust type Reader",
        "not checked: cannot read a change of a table",
        "differ: app.version and Version accept different values",
        "= numbers: SQL allows -1, 1 to 2147483647, Rust allows 0 to 4294967295",
        "= example: only SQL accepts -1",
        "= example: only Rust accepts 0",
        "= number of bytes: SQL allows 16, 32, Rust allows 32",
        "= first byte: SQL allows 2, Rust allows 3",
        "= example: only Rust accepts 10 bytes, the first is 0",
        "= SQL holds a number, Rust holds a text",
        "missing: the SQL type app.amount has no Rust type",
        "cannot read this condition",
        "= SQL refuses -2147483648, and no step that can be read refuses it in Rust",
        "unnamed: app.items.stock needs a type of its own",
        "left out: app.items: a rule over starts, ends (tests/fixtures/miss/types.sql:",
        "left out: app.items.starts: a rule about this kind of value",
        "left out: app.items.tags: a rule about a list",
        "0 match, 0 partly, 7 differ, 2 missing, 4 unnamed, 5 not checked, 3 left out",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    // A foreign key repeats a value that is checked elsewhere.
    assert!(!output.contains("app.items.owner"), "{output}");
    Ok(())
}

/// Each of these was once reported as a match, or not at all.
#[test]
fn pairs_that_only_look_equal_are_found() -> anyhow::Result<()> {
    let (success, output) = run("traps", "types.sql")?;
    assert!(!success);
    let expected = [
        "= longest text: SQL allows 100, Rust allows 63",
        "= longest text: SQL allows 9, Rust allows 63",
        "a test before this one has used the characters up",
        "= numbers: SQL allows 0 to 4294967295, Rust allows 1 to 4294967295",
        "this type does not hold one text, whole number or bytes",
        "= value: only Rust has `off`",
        "cannot tell the text from this option",
        "as_str gives `session.login`, serde gives `session_login`",
        "only serde names this enum, such as `on`, and that is for JSON",
        "sqlx stores an enum with repr as a number",
        "this has several texts",
        "cannot tell the text of this variant, name it with rename",
        "this public field takes any value, without the check",
        "Deserialize fills this type without the check",
        "differ: app.back_door and BackDoor accept different values",
        "differ: the default of app.items.code breaks its own rule",
        "differ: the default of app.items.mime breaks its own rule",
        "char(n) ignores spaces at the end",
        "cannot read a change of a type or table",
        "unnamed: app.fast.word needs a type of its own",
        "unnamed: app.items.ignores_case needs a type of its own",
        "unnamed: app.items.named needs a type of its own",
        "left out: app.items.tags: a list of any texts",
        "left out: app.items.place: no single type geometry is in these files",
        "left out: app.items.which: no single type kind is in these files",
        "differ: app.wrong_side and WrongSide accept different values",
        "= example: only SQL accepts \"a:0\"",
        "= example: only Rust accepts \"0:a\"",
        "differ: app.other_spelling and OtherSpelling accept different values",
        "= example: only SQL accepts \"Inbox\"",
        "= example: only Rust accepts \"INBOX\"",
        "cannot tell that try_from accepts exactly the numbers of the variants",
        "2 match, 0 partly, 9 differ, 1 missing, 4 unnamed, 13 not checked, 3 left out",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn known_columns_are_accepted_until_they_have_a_type() -> anyhow::Result<()> {
    let run = |known: &str| -> anyhow::Result<(bool, String)> {
        let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/known"))
            .args(["--sql", "types.sql", "--rust", "lib.rs", "--known", known])
            .output()?;
        Ok((output.status.success(), String::from_utf8(output.stdout)?))
    };
    let none = "0 match, 0 partly, 0 differ, 0 missing";
    assert_eq!(
        run("all.txt")?,
        (
            true,
            format!("{none}, 0 unnamed, 0 not checked, 0 left out, 2 known, 0 outdated\n")
        )
    );

    let (success, output) = run("old.txt")?;
    assert!(!success);
    let expected = [
        "unnamed: app.items.stock needs a type of its own",
        "outdated: app.items.gone is not a column that needs a type\n --> old.txt:2:1",
        "^^^^^^^^^^^^^^ delete this line",
        "1 unnamed, 0 not checked, 0 left out, 1 known, 1 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));

    // A column that cannot be compared has no type either.
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/unclear"
        ))
        .args([
            "--sql",
            "types.sql",
            "--rust",
            "src",
            "--known",
            "known.txt",
        ])
        .output()?;
    let output = String::from_utf8(output.stdout)?;
    assert!(output.contains("13 not checked, 0 left out, 1 known, 0 outdated"));

    // A missing list must not pass.
    assert!(!run("nowhere.txt")?.0);
    Ok(())
}

/// The rule is on the column, and the type is the one of the field that holds it.
#[test]
fn a_column_is_compared_with_the_type_of_its_field() -> anyhow::Result<()> {
    let (success, output) = run("columns", "types.sql")?;
    assert!(!success);
    let expected = [
        "differ: users.username and Username accept different values",
        "= longest text: SQL allows 20, Rust allows 30",
        "differ: users.status and Status accept different values",
        "= value: only Rust has `deleted`",
        "= Rust counts bytes, so this is only about ASCII texts",
        "0 match, 0 partly, 2 differ, 0 missing, 0 unnamed, 0 not checked, 0 left out",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn every_kind_of_value_is_compared_through_its_field() -> anyhow::Result<()> {
    let (success, output) = run("columns", "kinds.sql")?;
    assert!(!success);
    let expected = [
        "match: app.name and Name\n",
        "match: app.parts.version and Version\n",
        "differ: app.parts.stock and Stock accept different values",
        "= numbers: SQL allows 1 to 2147483647, Rust allows 0 to 65535",
        "differ: app.parts.digest and Digest accept different values",
        "= number of bytes: SQL allows 16, Rust allows 32",
        "differ: app.parts.code and Code accept different values",
        "= longest text: SQL allows 5, Rust allows 9",
        "differ: app.parts.name and Name accept different values",
        "= example: only Rust accepts \"admin\"",
        "differ: app.parts.level and Level accept different values",
        "= value: only Rust has `high`",
        "Part.level holds Level",
        "left out: app.parts.tags: a rule about a list",
        "2 match, 0 partly, 5 differ, 0 missing, 0 unnamed, 0 not checked, 1 left out",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    // A foreign key repeats a value that is checked elsewhere.
    assert!(!output.contains("app.parts.owner"), "{output}");
    Ok(())
}

#[test]
fn fields_are_found_by_the_names_that_sqlx_and_diesel_give() -> anyhow::Result<()> {
    let (success, output) = run("shapes", "types.sql")?;
    let expected = "\
match: app.boxes.state and Switch
match: app.categories.kind and Switch
match: app.categories.state and Switch
match: app.categories.type and Switch
match: app.log_entries.level and Switch
match: app.log_entries.state and Switch
match: app.old_logs.state and Switch
partly: app.categories.short_name accepts all that ShortName accepts, maybe more: this counts bytes, SQL counts characters (PLACE)
partly: app.words.word accepts all that WordText accepts, maybe more: this counts bytes, SQL counts characters (PLACE)
7 match, 2 partly, 0 differ, 0 missing, 0 unnamed, 0 not checked, 0 left out
";
    assert_eq!(
        (success, without_lines(&output)),
        (true, expected.to_owned())
    );
    Ok(())
}

/// Every rule in these files differs from a type that is easy to take for its partner.
#[test]
fn unclear_fields_are_not_compared() -> anyhow::Result<()> {
    let (success, output) = run("unclear", "types.sql")?;
    assert!(!success);
    let agree = "several structs could hold it, and they do not agree";
    let unclear = "the type of its field is unclear";
    let shared = "its struct could belong to several tables";
    let expected = [
        ("app.accounts.state", agree),
        ("app.badges.state", unclear),
        ("app.cards.level", unclear),
        ("app.drafts.other", unclear),
        ("app.drafts.state", unclear),
        ("app.events.state", shared),
        ("app.files.state", unclear),
        ("app.games.state", "SQL holds a number, Rust holds a text"),
        ("app.orders.phase", unclear),
        ("app.pages.state", unclear),
        ("app.queues.state", unclear),
        ("old.events.state", shared),
    ];
    let compared = expected.map(|(name, why)| format!("not checked: cannot compare {name}: {why}"));
    let others = [
        "not checked: cannot compare app.keys.state: cannot read its rule",
        "not checked: cannot compare app.links.state: cannot read its rule",
        "Job.state has a type without a rule",
        "the database gets another type than the one of this field",
        "no single type of this name is in these files",
        "the type of this field writes its texts with code of its own",
        "0 match, 0 partly, 0 differ, 0 missing, 7 unnamed, 14 not checked, 0 left out",
    ];
    compared
        .iter()
        .map(String::as_str)
        .chain(others)
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

fn run_links(sql: &str, known: &str) -> anyhow::Result<(bool, String)> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/links"))
        .args(["--sql", sql, "--rust", "src", "--verbose"])
        .args(["--known", known])
        .output()?;
    Ok((output.status.success(), String::from_utf8(output.stdout)?))
}

/// The structs hold plain texts, so only the list says which type a column belongs to.
#[test]
fn a_column_is_compared_with_the_type_that_the_list_names() -> anyhow::Result<()> {
    let (success, output) = run_links("types.sql", "known.txt")?;
    assert!(!success);
    let expected = [
        "match: app.letters.size and PaperSize\n",
        "differ: app.letters.reason and Reason accept different values",
        "= value: only Rust has `reminder`",
        "4 | app.letters.reason = Reason\n  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^ this line names the type",
        "differ: app.letters.title and Title accept different values",
        "= longest text: SQL allows 10, Rust allows 12",
        "not checked: cannot compare app.letters.weight: SQL holds a number, Rust holds a text",
        "not checked: cannot compare app.letters.stamp: no single type `Stamp` is in these files",
        "not checked: cannot compare app.letters.tone: Tone writes its texts with code of its own",
        "outdated: app.letters.gone is not a column that needs a type\n --> known.txt:9:1",
        "1 match, 0 partly, 2 differ, 0 missing, 0 unnamed, 3 not checked, 0 left out, 1 known, 1 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));

    // A plain line does not hide what a line with a type finds.
    let (success, output) = run_links("types.sql", "twice.txt")?;
    assert!(!success);
    let expected = [
        "differ: app.letters.reason and PaperSize accept different values",
        "outdated: app.letters.reason is not a column that needs a type\n --> twice.txt:2:1",
        "cannot compare app.letters.weight: no single type `Twice` is in these files",
        "1 match, 0 partly, 1 differ, 0 missing, 0 unnamed, 1 not checked, 0 left out, 4 known, 1 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn a_type_in_the_list_works_for_every_kind_of_value() -> anyhow::Result<()> {
    let (success, output) = run_links("more.sql", "more.txt")?;
    assert!(!success);
    let expected = [
        // Without its line, two structs would fit and not agree.
        "match: app.parcels.size and PaperSize\n",
        "match: app.parcels.both and Reason\n",
        "match: app.parcels.count and Count\n",
        "match: app.notes.kind and PaperSize\n",
        "match: app.notes.hand and Hand\n",
        "left out: app.notes: a rule over text, length (",
        "partly: app.parcels.site accepts all that Site accepts, maybe more",
        "differ: app.parcels.both and PaperSize accept different values",
        "differ: app.parcels.hand and Hand accept different values",
        "= longest text: SQL allows 5, Rust allows 6",
        "5 |   app.parcels.hand   =   Hand\n  |   ^^^^^^^^^^^^^^^^^^^^^^^^^^^ this line",
        "differ: app.parcels.digest and Digest accept different values",
        "= number of bytes: SQL allows 16, Rust allows 32",
        "not checked: cannot compare app.parcels.odd: cannot read its rule",
        // They have a type, repeat another column, or hold a list.
        "outdated: app.parcels.word is not a column that needs a type",
        "outdated: app.parcels.owner is not a column that needs a type",
        "outdated: app.parcels.tags is not a column that needs a type",
        // A line can name the type of an SQL type too.
        "differ: app.word and Hand accept different values",
        "5 match, 1 partly, 4 differ, 0 missing, 0 unnamed, 1 not checked, 2 left out, 2 known, 3 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn a_type_in_the_list_has_to_exist() -> anyhow::Result<()> {
    let (success, output) = run_links("more.sql", "empty.txt")?;
    assert!(!success);
    let expected = [
        "cannot compare app.parcels.both: no single type `` is in these files",
        "cannot compare app.parcels.count: no single type `Size = 1` is in these files",
        "cannot compare app.parcels.digest: no single type `digest` is in these files",
        "3 unnamed, 3 not checked, 2 left out, 5 known, 0 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn the_list_pairs_types_with_different_names() -> anyhow::Result<()> {
    let (success, output) = run_links("names.sql", "names.txt")?;
    assert!(!success);
    let expected = [
        "match: app.size_enum and PaperSize\n",
        "differ: app.fruit_enum and Fruit accept different values",
        "| ^^^^^^^^^^^^^^^^^^^^^^ this line names the type",
        "= value: only Rust has `black_currant`",
        "cannot compare app.lost_enum: no single type `Nobody` is in these files",
        // `Display` counts if serde agrees, and never on its own.
        "differ: app.jobs.state and JobState accept different values",
        "= value: only Rust has `failed`",
        "cannot compare app.jobs.label: cannot read the rule of JobLabel",
        "serde gives `ready`, Display gives `Ready`",
        "cannot compare app.jobs.alone: cannot read the rule of JobAlone",
        // The line counts more than the name, and each line counts.
        "match: app.jar and PaperSize\n",
        "match: app.twice_enum and PaperSize\n",
        "differ: app.twice_enum and Fruit accept different values",
        "differ: app.code_text and Hand accept different values",
        // `Display` has no one text for each variant.
        "cannot compare app.shown.rest: cannot read the rule of ShownRest",
        "cannot compare app.shown.filled: cannot read the rule of ShownFilled",
        "cannot compare app.shown.braces: cannot read the rule of ShownBraces",
        // What the database gets counts more than `Display`.
        "match: app.shown.both and ShownBoth\n",
        "match: app.shown.stored and ShownStored\n",
        "5 match, 0 partly, 4 differ, 0 missing, 0 unnamed, 6 not checked",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

/// The README of the examples promises these outputs.
#[test]
fn demos_print_what_their_files_say() -> anyhow::Result<()> {
    let folders = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples"))?
        .map(|entry| Ok(entry?.path()))
        .collect::<anyhow::Result<Vec<_>>>()?;
    // The others are public projects, which only CI downloads.
    let folders: Vec<_> = folders
        .into_iter()
        .filter(|path| path.join("output.txt").exists())
        .collect();
    assert_eq!(folders.len(), 11);
    // The scripts run the installed linter. Here that is this one.
    let own = Path::new(env!("CARGO_BIN_EXE_dbtype-lint")).with_file_name("");
    let others = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(own).chain(std::env::split_paths(&others)))?;
    for folder in folders {
        let output = Command::new(folder.join("run.sh"))
            .env("PATH", &path)
            .output()?;
        let output = String::from_utf8(output.stdout)?;
        let expected = std::fs::read_to_string(folder.join("output.txt"))?;
        assert_eq!(output, expected, "{}", folder.display());
    }
    Ok(())
}

#[test]
fn readme_names_this_version() {
    let step = concat!(
        "- uses: ownrun/dbtype-lint@v",
        env!("CARGO_PKG_VERSION"),
        "\n"
    );
    assert!(include_str!("../README.md").contains(step));
}

fn run_migrations(folder: &str, known: &str) -> anyhow::Result<(bool, String)> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/migrations"
        ))
        .args(["--migrations", folder, "--rust", "src", "--verbose"])
        .args(["--known", known])
        .output()?;
    Ok((output.status.success(), String::from_utf8(output.stdout)?))
}

/// PostgreSQL 17 has the same types and rules after these files.
#[test]
fn migrations_are_followed_in_their_order() -> anyhow::Result<()> {
    let (success, output) = run_migrations("steps", "known.txt")?;
    assert!(!success);
    let expected = [
        "match: code and Code\n",
        "match: fruit and Fruit\n",
        "match: mood and Mood\n",
        "match: pet and Pet\n",
        "match: size and Size\n",
        "match: state and State\n",
        "match: tool and Tool\n",
        "match: people.role and Role\n",
        "match: people.tariff and Plan\n",
        "match: people.color and Color\n",
        "match: people.level_2 and Level\n",
        "match: jobs.status and Status\n",
        "match: shelves.height and Height\n",
        "match: tags.word and Word\n",
        "left out: people: a rule over level, color (steps/1_start.sql:15)\n",
        // Only what the scripts can change is not checked.
        "cannot compare shelves.depth: cannot read its rule",
        "cannot compare shelves.width: cannot read its rule",
        "this migration can change it: a script does it only in some cases",
        "cannot compare boxes.lid: cannot read its rule",
        "this migration can change it: a script makes the statement",
        "14 match, 0 partly, 0 differ, 0 missing, 0 unnamed, 3 not checked, 3 left out, 3 known, 0 outdated",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    Ok(())
}

#[test]
fn a_migration_that_is_not_clear_is_never_guessed() -> anyhow::Result<()> {
    let (success, output) = run_migrations("unclear", "unclear.txt")?;
    assert!(!success);
    let expected = [
        "differ: mood and Mood accept different values",
        "= value: only Rust has `calm`",
        "match: boxes.lid and Lid\n",
        "cannot compare people.role: cannot read its rule",
        "cannot compare jobs.status: cannot read its rule",
        "no earlier migration creates the rule status_rule",
        "cannot read the rule of the SQL type pet",
        // The third file cannot be read at all, and names this table.
        "cannot compare shelves.height: cannot read its rule",
        "cannot compare shelves.depth: cannot read its rule",
        "left out: a migration that cannot be read",
        "left out: a change of elsewhere that cannot be followed: no earlier migration creates it",
        "left out: a function that can change tables or types (unclear/2.sql:14)",
        "left out: copies: columns that a query or another table makes",
        "1 match, 0 partly, 1 differ, 0 missing, 0 unnamed, 5 not checked",
    ];
    expected
        .iter()
        .for_each(|text| assert!(output.contains(text), "{text}\n---\n{output}"));
    // It does not match an unclear type, and does not stop at a change that says nothing.
    assert!(!output.contains("change of copies"), "{output}");
    assert!(!output.contains("change of boxes"), "{output}");
    Ok(())
}

/// The first line of each finding and match.
fn titles(arguments: &[&str]) -> anyhow::Result<Vec<String>> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"))
        .args(arguments)
        .arg("--verbose")
        .output()?;
    let error = String::from_utf8(output.stderr)?;
    anyhow::ensure!(error.is_empty(), "{error}");
    let text = String::from_utf8(output.stdout)?;
    let kinds = [
        "match: ",
        "differ: ",
        "not checked: ",
        "left out: ",
        "unnamed: ",
        "missing: ",
        "outdated: ",
    ];
    let is_title = |line: &&str| kinds.iter().any(|kind| line.starts_with(kind));
    let lines = text.lines().filter(is_title);
    Ok(lines.map(str::to_owned).collect())
}

#[test]
fn a_file_is_only_undone_if_it_is_one_of_a_pair() -> anyhow::Result<()> {
    // `V3__scale_down.sql` is a normal migration. `2_size_down.sql` would come before `2_size_up.sql`,
    // and drop a column that is not there yet.
    let found = titles(&["--migrations", "undo/steps", "--rust", "undo/src"])?;
    let expected = ["differ: users.size holds numbers that do not fit into User.size"];
    assert_eq!(found, expected);
    // Files for `--sql` are all read, so their comments count.
    let one = ["--sql", "undo/index_down.sql", "--rust", "undo/src"];
    for more in [
        ["--sql", "undo/index_up.sql"],
        ["--migrations", "undo/more"],
    ] {
        let found = titles(&[&one[..], &more[..]].concat())?;
        assert!(found.is_empty(), "{found:?}");
    }
    for folder in ["undo", "./undo"] {
        let found = titles(&[&one[..], &["--migrations", folder]].concat())?;
        let has = |word: &str| found.iter().any(|one| one.contains(word));
        assert!(!has("NULL") && !has("outdated"), "{found:?}");
    }
    Ok(())
}

#[test]
fn enums_of_sea_orm_have_the_texts_that_it_stores() -> anyhow::Result<()> {
    let expected = [
        "match: teas.form and Form",
        "match: teas.grade and Grade",
        "match: teas.kind and Kind",
        "match: teas.login and Login",
        "match: teas.origin and Origin",
        "match: teas.shade and Shade",
        "match: teas.sort and Sort",
        "match: teas.taste and Taste",
        "differ: teas.size and Size accept different values",
        "not checked: cannot compare teas.level: SQL holds a number, Rust holds a text",
        "not checked: cannot compare teas.role: cannot read the rule of Role",
    ];
    assert_eq!(
        titles(&["--sql", "orm/types.sql", "--rust", "orm"])?,
        expected
    );
    Ok(())
}

#[test]
fn the_first_type_of_a_column_says_nothing_if_a_later_one_is_different() -> anyhow::Result<()> {
    let expected = [
        "match: mood and Mood",
        "match: public.users.shade and Level",
        "match: public.users.status and Status",
        "differ: app.crews.size holds numbers that do not fit into Crew.size",
        "differ: pets.age can be NULL, and Pet.age cannot",
        "differ: public.users.same holds numbers that do not fit into User.same",
        "not checked: cannot compare public.users.level: cannot read its rule",
    ];
    let code = ["--rust", "retyped/src"];
    let found = titles(&[&["--sql", "retyped/sql"], &code[..]].concat())?;
    assert_eq!(found, expected);
    let expected = [
        "differ: users.id holds numbers that do not fit into User.id",
        "not checked: cannot compare users.level: cannot read its rule",
    ];
    let mysql = ["--database", "mysql", "--sql", "retyped/mysql.sql"];
    assert_eq!(titles(&[&mysql[..], &code[..]].concat())?, expected);
    Ok(())
}

#[test]
fn the_linter_needs_a_schema_or_migrations() -> anyhow::Result<()> {
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
            .current_dir(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/migrations"
            ))
            .args(["--rust", "src"])
            .args(arguments)
            .output()
    };
    assert_eq!(run(&[])?.status.code(), Some(2));
    // A project can have both.
    let both = run(&[
        "--sql",
        "unclear/1.sql",
        "--migrations",
        "steps/11_both.sql",
    ])?;
    let text = String::from_utf8(both.stdout)?;
    assert!(text.contains("\n5 match, "), "{text}");
    Ok(())
}
