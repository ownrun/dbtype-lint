//! Put what a migration can change in doubt, and say why.

use std::collections::BTreeSet;

use crate::report::{Place, Unreadable};
use crate::sql::migrations::table::{Body, Failure, Table, Type};
use crate::sql::migrations::{Migrations, last};

impl Migrations {
    /// Put a table or a type in doubt, and say why.
    pub(super) fn give_up(&mut self, name: &str, why: Failure, here: &Place) {
        let why = match why {
            Failure::Exists => "an earlier migration creates it".to_owned(),
            Failure::Unclear(why) => why,
        };
        self.doubt(&why, here, |key| last(key) == last(name));
        let what = format!("a change of {name} that cannot be followed: {why}");
        self.left_out.push((what, here.clone()));
    }

    fn doubt(&mut self, why: &str, here: &Place, is_meant: impl Fn(&str) -> bool) -> bool {
        let doubt = Unreadable {
            what: format!("this migration can change it: {why}"),
            place: here.clone(),
        };
        let tables = self.tables.iter_mut().filter(|(name, _)| is_meant(name));
        let mut found = false;
        tables.for_each(|(_, table)| {
            found = true;
            table.is_unsure = true;
            let columns = table.columns.iter_mut();
            columns.for_each(|column| column.doubt = Some(doubt.clone()));
        });
        let types = self.types.iter_mut().filter(|(name, _)| is_meant(name));
        types.for_each(|(_, ty)| {
            found = true;
            ty.doubt = Some(doubt.clone());
        });
        found
    }

    /// Doubt everything that the text names.
    pub(super) fn doubt_words(&mut self, text: &str, why: &str, here: &Place) -> bool {
        let text = text.to_lowercase();
        let words: BTreeSet<_> = text
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .collect();
        self.doubt(why, here, |name| words.contains(last(name)))
    }

    /// Everything that has a name, with what it belongs to.
    pub(super) fn names(&self) -> BTreeSet<(&str, &str)> {
        let tables = self.tables.iter().flat_map(|(name, table)| {
            let columns = table.columns.iter().map(|column| column.name.as_str());
            let rules = table.constraints.iter().map(|rule| rule.name.as_str());
            let own = columns.chain(rules).map(|found| (name.as_str(), found));
            own.chain([("", last(name))])
        });
        let types = self.types.iter().flat_map(|(name, ty)| {
            let words = match &ty.body {
                Body::Enum(words) => &words[..],
                Body::Domain(..) => &[],
            };
            let rules = ty.constraints.iter().map(|rule| rule.name.as_str());
            let own = words.iter().map(String::as_str).chain(rules);
            own.map(|found| (name.as_str(), found))
                .chain([("", last(name))])
        });
        tables.chain(types).collect()
    }

    /// Keep both states, and doubt every column and type that is not the same in them.
    pub(super) fn differs_from(&mut self, before: &Self, here: &Place) -> bool {
        let doubt = Unreadable {
            what: "this migration can change it: a script does it only in some cases".to_owned(),
            place: here.clone(),
        };
        let mut found = false;
        let mut mark = |old: &mut Option<Unreadable>| {
            found = true;
            old.get_or_insert_with(|| doubt.clone());
        };
        before.tables.iter().for_each(|(name, old)| {
            let Some(table) = self.tables.get_mut(name) else {
                let mut old = old.clone();
                old.columns.iter_mut().for_each(|c| mark(&mut c.doubt));
                self.tables.insert(name.clone(), old);
                return;
            };
            let now = table.clone();
            old.columns.iter().for_each(|column| {
                if table.columns.iter().all(|c| c.name != column.name) {
                    table.columns.push(column.clone());
                }
            });
            let rules = |table: &Table, column: &str| {
                let rules = table.constraints.iter();
                rules
                    .filter(|rule| rule.mentions(column))
                    .map(|rule| rule.rule.clone())
                    .collect::<Vec<_>>()
            };
            table.columns.iter_mut().for_each(|column| {
                let was = old.columns.iter().find(|c| c.name == column.name);
                let is_now = now.columns.iter().any(|c| c.name == column.name);
                if was.is_none_or(|was| was.takes_null != column.takes_null) {
                    column.takes_null = None;
                }
                let is_same = is_now
                    && was.is_some_and(|was| was.is_same(column))
                    && rules(old, &column.name) == rules(&now, &column.name);
                if !is_same {
                    mark(&mut column.doubt);
                }
            });
        });
        self.tables
            .iter_mut()
            .filter(|(name, _)| !before.tables.contains_key(*name))
            .flat_map(|(_, table)| &mut table.columns)
            .for_each(|column| mark(&mut column.doubt));
        before.types.iter().for_each(|(name, old)| {
            let ty = self.types.entry(name.clone()).or_insert_with(|| Type {
                doubt: Some(doubt.clone()),
                ..old.clone()
            });
            let rules = |ty: &Type| {
                let rules = ty.constraints.iter();
                rules.map(|rule| rule.rule.clone()).collect::<Vec<_>>()
            };
            if ty.body != old.body
                || rules(ty) != rules(old)
                || ty.doubt.is_some() != old.doubt.is_some()
            {
                mark(&mut ty.doubt);
            }
        });
        self.types
            .iter_mut()
            .filter(|(name, _)| !before.types.contains_key(*name))
            .for_each(|(_, ty)| mark(&mut ty.doubt));
        found
    }
}
