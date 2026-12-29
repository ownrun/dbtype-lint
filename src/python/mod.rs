//! Read Python: enums, `Literal` types, and the tables of SQLAlchemy.

mod columns;
mod enums;
mod modules;
mod tables;
pub mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crate::code::{File, Language, values_of};
use crate::compare::plain;
use crate::python::columns::Types;
use crate::python::enums::{exact, is_literal};
use crate::python::modules::{Module, Owner};
use crate::python::tree::{Expr, Item, Top, top};
use crate::report::Finding;
use crate::rust::RustType;

#[derive(Debug, Default)]
pub struct Python {
    modules: Vec<Module>,
    /// The files by the last part of their path.
    ends: BTreeMap<String, Vec<usize>>,
    findings: Vec<Finding>,
    /// `type_annotation_map` can give each type of a field another way into the database.
    has_map: bool,
}

impl Python {
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let file = File { path, text };
        let Some(tree) = file.parse(&tree_sitter_python::LANGUAGE.into()) else {
            return;
        };
        let root = tree.root_node();
        let mut found = Top::default();
        top(file, root, &mut found);
        self.has_map |= text.contains("type_annotation_map");
        // Only a broken class or assignment can hide something that matters here.
        let broken = crate::code::children(root).into_iter();
        let broken = broken.filter(|one| one.is_error());
        self.findings
            .extend(broken.map(|one| file.unread(one, Language::Python)));
        let module = Module::new(path, found);
        let at = self.modules.len();
        if let Some(last) = module.last() {
            self.ends.entry(last.to_owned()).or_default().push(at);
        }
        self.modules.push(module);
    }

    /// The types of all files.
    pub fn finish(self) -> (Vec<RustType>, Vec<Finding>) {
        let (mut found, mut rows, mut types) = (Vec::new(), Vec::new(), Types::default());
        for module in &self.modules {
            for (name, item) in &module.items {
                match item {
                    Item::Class(class) => {
                        let owner = Owner { module, class };
                        let kind = self.kind(owner, 0);
                        match kind.is_enum {
                            true => found.extend(self.enum_types(owner, kind)),
                            false => rows.extend(self.model(owner, &mut types)),
                        }
                    }
                    Item::Value(Expr::Of(of, all), place) if is_literal(of) => {
                        let values = self.literals(module, all, 0);
                        let values = values.and_then(|all| values_of(&all));
                        let new =
                            |values| RustType::new(name.clone(), place.clone(), exact(values));
                        found.extend(values.map(new));
                    }
                    Item::Value(Expr::Call(call), _) if call.last() == "Table" => {
                        rows.extend(self.core_table(module, name, call, &mut types));
                    }
                    Item::Value(..) | Item::Function => {}
                }
            }
        }
        // `Enum(Status)` says what the SQL type of that name has. If two columns do not agree, only one
        // of them can have that type.
        let of = |name: &str| {
            let all = types
                .all
                .iter()
                .filter(|one| plain(&one.name) == plain(name));
            all.count()
        };
        let is_enum = |ty: &RustType| ty.has_ways() && of(&ty.name) == 1;
        let is_told = found
            .iter()
            .filter(|ty| is_enum(ty))
            .map(|ty| plain(&ty.name));
        let is_told: BTreeSet<_> = is_told.collect();
        let has_ways = found
            .iter()
            .filter(|ty| ty.has_ways())
            .map(|ty| plain(&ty.name));
        let has_ways: BTreeSet<_> = has_ways.collect();
        found.retain(|ty| !(ty.has_ways() && is_told.contains(&plain(&ty.name))));
        let mut told = types.all;
        told.retain(|ty| {
            let name = plain(&ty.name);
            is_told.contains(&name) || !has_ways.contains(&name)
        });
        found.extend(told);
        found.extend(rows);
        (found, self.findings)
    }
}
