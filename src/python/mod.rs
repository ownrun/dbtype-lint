//! Read Python: enums, `Literal` types, and the tables of SQLAlchemy, SQLModel and Django.

mod choices;
mod columns;
mod declarations;
mod django;
mod enums;
mod modules;
mod sqlmodel;
mod tables;
pub mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crate::code::{File, Language, values_of};
use crate::compare::plain;
use crate::python::columns::Types;
use crate::python::declarations::top;
use crate::python::enums::is_literal;
use crate::python::modules::{Module, Owner};
use crate::python::tree::{Expr, Item, Top};
use crate::report::Finding;
use crate::rust::{Definition, RustType};

#[derive(Debug, Default)]
pub struct Python {
    modules: Vec<Module>,
    /// The files by the last part of their path.
    ends: BTreeMap<String, Vec<usize>>,
    findings: Vec<Finding>,
    /// A `type_annotation_map` gives enums another way into the database.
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
        found.name_libraries();
        // Only a broken class or assignment can hide something that matters here.
        let broken = crate::code::children(root).into_iter();
        let broken = broken.filter(|one| one.is_error());
        self.findings
            .extend(broken.map(|one| file.unread(one, Language::Python)));
        let module = Module::new(
            path,
            found,
            text.matches("type_annotation_map").count(),
            file.place(root),
        );
        let at = self.modules.len();
        if let Some(last) = module.last() {
            self.ends.entry(last.to_owned()).or_default().push(at);
        }
        self.modules.push(module);
    }

    /// The types of all files.
    pub fn finish(mut self) -> (Vec<RustType>, Vec<Finding>) {
        let (mut found, mut rows, mut types) = (Vec::new(), Vec::new(), Types::default());
        self.has_map = self.modules.iter().any(|module| self.maps_enums(module));
        for module in &self.modules {
            for map in maps(module) {
                if let (module, Expr::Map(all)) = self.follow(module, map, 0) {
                    let all = all.iter().map(|(_, value)| value);
                    all.for_each(|one| self.declare_inner(module, one, &mut types, 0));
                }
            }
            for (name, item) in &module.items {
                match item {
                    Item::Class(class) => {
                        let owner = Owner { module, class };
                        let kind = self.kind(owner, 0);
                        match kind.is_enum {
                            true => found.extend(self.enum_types(owner, kind)),
                            false if class.is_table => {
                                rows.extend(self.sqlmodel(owner, &mut types))
                            }
                            false => {
                                let row = self.model(owner, &mut types);
                                rows.extend(row.or_else(|| self.django_model(owner, &mut types)));
                            }
                        }
                    }
                    Item::Value(Expr::Of(of, all), place) if is_literal(of) => {
                        let values = self.literals(module, all, 0);
                        let values = values.and_then(|all| values_of(&all));
                        let new = |values| {
                            RustType::new(name.clone(), place.clone(), Definition::exact(values))
                        };
                        found.extend(values.map(new));
                    }
                    Item::Value(Expr::Call(call), _) if call.last() == "Table" => {
                        rows.extend(self.core_table(module, name, call, &mut types));
                    }
                    Item::Value(..) | Item::Function => {}
                }
            }
        }
        // `Enum(Status)` says which type is the SQL type of that name, so no other one is. If two
        // columns do not agree, only one of them can have it.
        let mut counts: BTreeMap<_, u32> = BTreeMap::new();
        for ty in types.all.iter().filter(|ty| !ty.is_only_for_field) {
            *counts.entry(plain(&ty.name)).or_default() += 1;
        }
        let mut unread = types.unread;
        unread.retain(|ty| *counts.entry(plain(&ty.name)).or_default() == 0);
        unread.dedup_by(|one, other| plain(&one.name) == plain(&other.name));
        let is_told = |ty: &RustType| counts.get(&plain(&ty.name)).is_some_and(|count| *count < 2);
        found.retain(|ty| !(ty.is_enum_of_code() && is_told(ty)));
        for ty in found.iter_mut().filter(|ty| is_told(ty)) {
            ty.is_only_for_field = true;
        }
        let rest: BTreeSet<_> = found.iter().map(|ty| plain(&ty.name)).collect();
        for ty in types.all.iter_mut().filter(|ty| !is_told(ty)) {
            ty.is_only_for_field |= rest.contains(&plain(&ty.name));
        }
        found.extend(types.all);
        found.extend(unread);
        for ty in types.unsure {
            if !found.iter().any(|one| one.is_called(&ty.name)) {
                found.push(ty);
            }
        }
        found.extend(rows);
        (found, self.findings)
    }

    /// Whether a `type_annotation_map` in this file says how enums are written.
    fn maps_enums(&self, module: &Module) -> bool {
        let maps = maps(module);
        let is_enum = |key: &Expr| {
            let said = self.said(module, key, 0);
            let is_library =
                |name: &[String]| name.last().is_some_and(|last| last.ends_with("Enum"));
            match said.ty {
                Expr::Of(..) => false,
                Expr::Name(name) => {
                    is_library(name) || self.enum_of(said.module, said.ty).is_some()
                }
                _ => true,
            }
        };
        // If the text has more of them, code changes one.
        maps.len() < module.maps
            || maps.iter().any(|map| match self.follow(module, map, 0).1 {
                Expr::Map(all) => all.iter().any(|(key, _)| is_enum(key)),
                _ => true,
            })
    }
}

/// The `type_annotation_map` of each base class and registry in the file.
fn maps(module: &Module) -> Vec<&Expr> {
    fn of<'a>(name: &str, value: &'a Expr) -> Option<&'a Expr> {
        const NAME: &str = "type_annotation_map";
        match value {
            value if name == NAME => Some(value),
            Expr::Call(call) => call.named(NAME),
            _ => None,
        }
    }
    let all = module.items.iter().flat_map(|(name, item)| match item {
        Item::Value(value, _) => of(name, value).into_iter().collect(),
        Item::Class(class) => {
            let all = class.attributes.iter();
            all.filter_map(|one| of(&one.name, one.value.as_ref()?))
                .collect()
        }
        Item::Function => Vec::new(),
    });
    all.collect()
}
