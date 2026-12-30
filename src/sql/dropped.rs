//! Tables that a migration drops or renames, and that no later one makes again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterTableOperation, ObjectName, ObjectType, RenameTableNameKind, Spanned as _, Statement,
};
use sqlparser::tokenizer::{Token, TokenWithSpan};

use crate::report::Place;
use crate::sql::database::Database;
use crate::sql::migrations::{known, last};
use crate::sql::place;

#[derive(Debug, Clone, Default)]
pub struct Dropped {
    /// Where it happens, and the new name if there is one.
    pub tables: BTreeMap<String, (Place, Option<String>)>,
}

impl Dropped {
    pub fn read(&mut self, database: Database, path: &Arc<Path>, tokens: &[TokenWithSpan]) {
        let texts = tokens.iter().filter_map(|token| match &token.token {
            Token::Whitespace(_) => None,
            token => Some(token.to_string().to_lowercase()),
        });
        let text = texts.collect::<Vec<_>>().join(" ");
        let is_drop = text.starts_with("drop table");
        let is_rename = ["alter table", "rename table"]
            .iter()
            .any(|start| text.starts_with(start))
            && text.contains("rename");
        // Every other statement with the name can make it again, also as a view or in a block.
        if !is_drop {
            let words = words(&text);
            self.tables.retain(|name, _| !words.contains(last(name)));
        }
        if !is_drop && !is_rename {
            return;
        }
        let mut add = |name: &ObjectName, new: Option<&ObjectName>| {
            let new = new.map(|new| last(&known(new)).to_owned());
            let at = place(path, name.span());
            self.tables.insert(known(name), (at, new));
        };
        match database.parse(tokens) {
            Ok(Statement::Drop {
                object_type: ObjectType::Table,
                names,
                ..
            }) => names.iter().for_each(|name| add(name, None)),
            Ok(Statement::AlterTable(alter)) => {
                for operation in &alter.operations {
                    if let AlterTableOperation::RenameTable {
                        table_name: RenameTableNameKind::As(new) | RenameTableNameKind::To(new),
                    } = operation
                    {
                        add(&alter.name, Some(new));
                    }
                }
            }
            Ok(Statement::RenameTable(all)) => {
                all.iter()
                    .for_each(|one| add(&one.old_name, Some(&one.new_name)));
                // `RENAME TABLE orders TO old, new TO orders`
                all.iter().for_each(|one| {
                    self.tables.remove(&known(&one.new_name));
                });
            }
            _ => {}
        }
    }

    /// Only the tables that the code names, and that it does not make itself.
    pub fn retain_named(&mut self, code: &[(Arc<Path>, String)]) {
        if self.tables.is_empty() {
            return;
        }
        let makes = [
            "create temp",
            "create view",
            "replace view",
            "materialized view",
        ];
        let (mut named, mut made) = (BTreeSet::new(), BTreeSet::new());
        for (_, text) in code {
            let text = text.to_lowercase();
            let words = words(&text);
            let found = self.tables.keys().filter(|name| words.contains(last(name)));
            let found: Vec<_> = found.cloned().collect();
            if makes.iter().any(|one| text.contains(one)) {
                made.extend(found.iter().cloned());
            }
            named.extend(found);
        }
        self.tables
            .retain(|name, _| named.contains(name) && !made.contains(name));
    }

    /// A project can move a table to a second database, with a folder of its own. Files of one folder
    /// that make a table and never drop or rename it are about such a database.
    pub fn forget_made(&mut self, others: &BTreeMap<Arc<Path>, String>) {
        let mut folders = BTreeMap::<_, String>::new();
        for (path, text) in others {
            let all = folders.entry(path.parent()).or_default();
            all.push_str(&text.to_lowercase());
            all.push(';');
        }
        for text in folders.values() {
            let of = |start: &str| {
                let found = text.split(';').filter(|one| one.contains(start));
                found.flat_map(words).collect::<BTreeSet<_>>()
            };
            let (made, mut dropped) = (of("create"), of("drop table"));
            dropped.extend(of("rename"));
            self.tables
                .retain(|name, _| !made.contains(last(name)) || dropped.contains(last(name)));
        }
    }
}

/// The words of a text, without the signs between them.
pub(crate) fn words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .collect()
}
