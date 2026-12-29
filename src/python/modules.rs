//! Find what a name means in a file, through its imports.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use crate::python::Python;
use crate::python::tree::{Class, Expr, Import, Item, Top};

#[derive(Debug)]
pub(super) struct Module {
    /// `app/models/__init__.py` is `app`, `models`.
    parts: Vec<String>,
    is_package: bool,
    pub(super) items: BTreeMap<String, Item>,
    imports: BTreeMap<String, Import>,
    stars: Vec<Import>,
}

/// Something in a file.
#[derive(Debug, Clone, Copy)]
pub(super) struct Found<'a> {
    pub(super) module: &'a Module,
    pub(super) item: &'a Item,
}

/// A class, and the file that it is in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Owner<'a> {
    pub(super) module: &'a Module,
    pub(super) class: &'a Class,
}

/// Longer ways through imports are circles.
const MOST: u8 = 9;

impl Module {
    pub(super) fn new(path: &Path, top: Top) -> Self {
        let parts = path.iter().map(Path::new);
        let parts = parts.filter(|part| {
            let mut inner = part.components();
            matches!(inner.next(), Some(Component::Normal(_)))
        });
        let mut parts: Vec<_> = parts
            .map(|part| part.to_string_lossy().into_owned())
            .collect();
        let last = parts.pop().unwrap_or_default();
        let last = last.trim_end_matches(".py");
        let is_package = last == "__init__";
        if !is_package {
            parts.push(last.to_owned());
        }
        Self {
            parts,
            is_package,
            items: top.items.into_iter().collect(),
            imports: top.imports.into_iter().collect(),
            stars: top.stars,
        }
    }
}

impl Module {
    /// The name that an import ends with.
    pub(super) fn last(&self) -> Option<&str> {
        self.parts.last().map(String::as_str)
    }
}

impl Python {
    /// The files that an import means. `more` are other parts of its path.
    fn files(&self, from: &Module, import: &Import, more: &[String]) -> Option<&Module> {
        let mut wanted = Vec::new();
        if import.level > 0 {
            let up = import.level - usize::from(from.is_package);
            wanted.extend_from_slice(from.parts.get(..from.parts.len().checked_sub(up)?)?);
        }
        wanted.extend(import.module.iter().chain(more).cloned());
        let near = self.ends.get(wanted.last()?)?.iter();
        let near: Vec<_> = near.filter_map(|at| self.modules.get(*at)).collect();
        if import.level > 0 {
            return near.into_iter().find(|one| one.parts == wanted);
        }
        // The folder that Python starts in is not known. Of two `app/models.py`, the one next to
        // this file is meant.
        let whole = |one: &&&Module| one.parts.ends_with(&wanted);
        let short = |one: &&&Module| wanted.ends_with(&one.parts);
        let mut all: Vec<_> = near.iter().filter(whole).collect();
        if all.is_empty() {
            all = near.iter().filter(short).collect();
        }
        let shared = |one: &Module| {
            let pairs = one.parts.iter().zip(&from.parts);
            pairs.take_while(|(one, other)| one == other).count()
        };
        let most = all.iter().map(|one| shared(one)).max()?;
        let mut all = all.into_iter().filter(|one| shared(one) == most);
        all.next().filter(|_| all.next().is_none()).copied()
    }

    /// What the name means in this file. Nothing if it is not in these files.
    pub(super) fn find<'a>(
        &'a self,
        module: &'a Module,
        name: &[String],
        depth: u8,
    ) -> Option<Found<'a>> {
        let first = name.first().filter(|_| depth < MOST)?;
        if let Some(item) = module.items.get(&name.join(".")) {
            return Some(Found { module, item });
        }
        if let Some(import) = module.imports.get(first) {
            let rest = name.get(1..)?;
            let all = import.name.as_slice().iter().chain(rest).cloned();
            let all: Vec<_> = all.collect();
            // `from app import models` can mean a file or something in `app/__init__.py`.
            return (0..all.len()).find_map(|at| {
                let (more, name) = all.split_at(at);
                self.find(self.files(module, import, more)?, name, depth + 1)
            });
        }
        let stars = module.stars.iter();
        let stars = stars.filter_map(|one| self.files(module, one, &[]));
        let mut found = stars.filter_map(|one| self.find(one, name, depth + 1));
        found.next()
    }

    /// What a name means in a class. Nothing if it is not in these files.
    pub(super) fn find_in<'a>(&'a self, owner: Owner<'a>, name: &[String]) -> Option<Found<'a>> {
        let nested = [owner.class.name.clone()];
        let nested: Vec<_> = nested.into_iter().chain(name.iter().cloned()).collect();
        let own = owner.module.items.get(&nested.join("."));
        let own = own.map(|item| Found {
            module: owner.module,
            item,
        });
        own.or_else(|| self.find(owner.module, name, 0))
    }

    /// Follow names such as `StatusType = Status` to what they stand for.
    pub(super) fn follow<'a>(
        &'a self,
        module: &'a Module,
        expr: &'a Expr,
        depth: u8,
    ) -> (&'a Module, &'a Expr) {
        if let Expr::Name(name) = expr
            && depth < MOST
            && let Some(found) = self.find(module, name, 0)
            && let Item::Value(value, _) = found.item
        {
            return self.follow(found.module, value, depth + 1);
        }
        (module, expr)
    }

    /// The bases of a class that are in these files.
    pub(super) fn bases<'a>(&'a self, owner: Owner<'a>) -> impl Iterator<Item = Owner<'a>> {
        let names = owner.class.bases.iter().filter_map(|base| match base {
            // `Base[int]`
            Expr::Name(name) | Expr::Of(name, _) => Some(name),
            _ => None,
        });
        names.filter_map(move |name| {
            let found = self.find_in(owner, name)?;
            match found.item {
                Item::Class(class) if !std::ptr::eq(class, owner.class) => Some(Owner {
                    module: found.module,
                    class,
                }),
                _ => None,
            }
        })
    }
}
