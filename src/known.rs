//! The list of columns that may go without a type for now, and the columns that need a type.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crate::report::{Finding, Kind, Place};
use crate::sql;

/// A line of the list: `app.users.note`, or with its type `app.users.status = Status`.
pub(super) struct KnownLine {
    /// Or an SQL type, if the line names a Rust type.
    pub(super) column: String,
    pub(super) ty: Option<String>,
    pub(super) place: Place,
}

pub(super) fn known_lines(path: &Path, text: &str) -> Vec<KnownLine> {
    let path: Arc<Path> = Arc::from(path);
    text.lines()
        .enumerate()
        .map(|(at, line)| (at, line.trim(), line.len() - line.trim_start().len()))
        .filter(|(_, line, _)| !line.is_empty() && !line.starts_with('#'))
        .map(|(at, line, indent)| {
            let (column, ty) = match line.split_once('=') {
                Some((column, ty)) => (column.trim(), Some(ty.trim().to_owned())),
                None => (line, None),
            };
            KnownLine {
                column: column.to_owned(),
                ty,
                place: Place {
                    path: Arc::clone(&path),
                    line: at + 1,
                    column: indent + 1,
                    width: line.chars().count(),
                },
            }
        })
        .collect()
}

/// Take the columns out that the list names. The findings are lines that name no such column, so
/// that the list only gets shorter.
pub(super) fn accept_known(
    unnamed: &mut BTreeMap<String, Finding>,
    lines: Vec<KnownLine>,
) -> Vec<Finding> {
    lines
        .into_iter()
        .filter(|line| unnamed.remove(&line.column).is_none())
        .map(|line| Finding {
            kind: Kind::Outdated,
            rule: None,
            title: format!("{} is not a column that needs a type", line.column),
            places: vec![(line.place, "delete this line".to_owned())],
            notes: Vec::new(),
        })
        .collect()
}

/// Columns that do not leave their rule to a type. A text always needs one, a number or bytes only
/// if there is a rule.
pub(super) fn unnamed(schema: &sql::Schema) -> BTreeMap<String, Finding> {
    schema
        .items
        .iter()
        .filter(|(_, item)| !item.is_type && !item.is_reference && schema.is_known(item))
        .filter(|(_, item)| !item.is_array)
        .filter(|(_, item)| schema.is_text(item) || !item.checks.is_empty())
        .filter_map(|(name, item)| {
            let label = match (schema.base(item), &item.checks[..]) {
                (Some(_), []) => return None,
                (Some(base), _) => format!("this column adds a rule to {base}"),
                (None, []) if item.is_list() => "this column lists its values".to_owned(),
                (None, []) => "this column takes any text".to_owned(),
                (None, _) => "this column has a rule of its own".to_owned(),
            };
            let finding = Finding {
                kind: Kind::Unnamed,
                rule: None,
                title: format!("{name} needs a type of its own"),
                places: vec![(item.place.clone(), label)],
                notes: Vec::new(),
            };
            Some((name.clone(), finding))
        })
        .collect()
}
