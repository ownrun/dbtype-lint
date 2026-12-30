//! What the tests of the program share.

use std::process::Command;

/// Run the linter in a folder of `fixtures`. The answers are whether it found nothing, and its output.
pub fn lint(folder: &str, arguments: &[&str]) -> anyhow::Result<(bool, String)> {
    let output = Command::new(env!("CARGO_BIN_EXE_dbtype-lint"))
        .current_dir(format!(
            "{}/tests/fixtures/{folder}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .args(arguments)
        .output()?;
    Ok((output.status.success(), String::from_utf8(output.stdout)?))
}
