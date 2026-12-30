//! Find what a name means in a file, through its imports.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use crate::python::Python;
use crate::python::tree::{Class, Expr, Import, Item, Top};
use crate::report::Place;

#[derive(Debug)]
pub(super) struct Module {
    /// `app/models/__init__.py` is `app`, `models`.
    pub(super) parts: Vec<String>,
    is_package: bool,
    /// A class without anything, for the code outside of all classes.
    pub(super) top: Class,
    /// Classes with another meaning in the same file, such as in `except ImportError`.
    pub(super) unsure: BTreeSet<String>,
    pub(super) items: BTreeMap<String, Item>,
    imports: BTreeMap<String, Import>,
    stars: Vec<Import>,
    /// How often the text has `type_annotation_map`.
    pub(super) maps: usize,
}

/// Something in a file.
#[derive(Debug, Clone, Copy)]
pub(super) struct Found<'a> {
    pub(super) module: &'a Module,
    pub(super) item: &'a Item,
}

impl<'a> Found<'a> {
    pub(super) const fn class(self) -> Option<Owner<'a>> {
        match self.item {
            Item::Class(class) => Some(Owner {
                module: self.module,
                class,
            }),
            _ => None,
        }
    }
}

/// A class, and the file that it is in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Owner<'a> {
    pub(super) module: &'a Module,
    pub(super) class: &'a Class,
}

impl Owner<'_> {
    /// Whether the name has another meaning in the same file too.
    pub(super) fn is_unsure(self) -> bool {
        self.module.unsure.contains(&self.class.name)
    }
}

/// Nobody writes longer ways through names and imports.
const MOST: u8 = 30;

impl Module {
    pub(super) fn new(path: &Path, top: Top, maps: usize, start: Place) -> Self {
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
        // With one value in `if` and another in `else`, nobody knows which one counts.
        let mut seen: BTreeSet<_> = top.imports.iter().map(|(name, _)| name.clone()).collect();
        let (mut items, mut unsure) = (BTreeMap::new(), BTreeSet::new());
        for (name, mut item) in top.items {
            let is_again = !seen.insert(name.clone());
            if is_again && matches!(item, Item::Class(_)) {
                unsure.insert(name.clone());
            }
            if let Item::Value(value, _) = &mut item
                && value.is_plain()
                && top.changed.contains(&name)
            {
                *value = Expr::Other;
            }
            if let Item::Value(value @ (Expr::Text(_) | Expr::Number(_) | Expr::List(_)), _) =
                &mut item
                && is_again
            {
                *value = Expr::Other;
            }
            items.insert(name, item);
        }
        Self {
            parts,
            is_package,
            top: Class::new(String::new(), start),
            unsure,
            items,
            imports: top.imports.into_iter().collect(),
            stars: top.stars,
            maps,
        }
    }

    /// The name that an import ends with.
    pub(super) fn last(&self) -> Option<&str> {
        self.parts.last().map(String::as_str)
    }

    /// The folder that the file is in.
    pub(super) fn folder(&self) -> &[String] {
        match self.parts.split_last() {
            Some((_, folder)) if !self.is_package => folder,
            _ => &self.parts,
        }
    }

    /// Whether this is the file `apps.py`, and not a folder of that name.
    pub(super) fn is_apps(&self) -> bool {
        !self.is_package && self.last() == Some("apps")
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
    pub(super) fn find<'a>(&'a self, module: &'a Module, name: &[String]) -> Option<Found<'a>> {
        self.search(module, name, 0, &mut BTreeSet::new())
    }

    /// `seen` has the places that lead nowhere, as files can import each other.
    fn search<'a>(
        &'a self,
        module: &'a Module,
        name: &[String],
        depth: u8,
        seen: &mut BTreeSet<(*const Module, String)>,
    ) -> Option<Found<'a>> {
        let first = name.first().filter(|_| depth < MOST)?;
        let whole = name.join(".");
        if let Some(item) = module.items.get(&whole) {
            return Some(Found { module, item });
        }
        if !seen.insert((std::ptr::from_ref(module), whole)) {
            return None;
        }
        if let Some(import) = module.imports.get(first) {
            let rest = name.get(1..)?;
            let all = import.name.as_slice().iter().chain(rest).cloned();
            let all: Vec<_> = all.collect();
            // `from app import models` can mean a file or something in `app/__init__.py`.
            return (0..all.len()).find_map(|at| {
                let (more, name) = all.split_at(at);
                self.search(self.files(module, import, more)?, name, depth + 1, seen)
            });
        }
        let stars = module.stars.iter();
        let stars = stars.filter_map(|one| self.files(module, one, &[]));
        let mut found = stars.filter_map(|one| self.search(one, name, depth + 1, seen));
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
        own.or_else(|| self.find(owner.module, name))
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
            && let Some(found) = self.find(module, name)
            && let Item::Value(value, _) = found.item
        {
            return self.follow(found.module, value, depth + 1);
        }
        (module, expr)
    }

    pub(super) fn text(&self, module: &Module, value: &Expr) -> Option<String> {
        match self.follow(module, value, 0).1 {
            Expr::Text(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// The bases of a class that are in these files.
    pub(super) fn bases<'a>(&'a self, owner: Owner<'a>) -> impl Iterator<Item = Owner<'a>> {
        let names = owner.class.bases.iter().filter_map(|base| match base {
            // `Base[int]`
            Expr::Name(name) | Expr::Of(name, _) => Some(name),
            _ => None,
        });
        let bases = names.filter_map(move |name| self.find_in(owner, name)?.class());
        bases.filter(move |base| !std::ptr::eq(base.class, owner.class))
    }
    /// The class and all its bases, in the order in which Python looks for a name in them.
    pub(super) fn line<'a>(&'a self, owner: Owner<'a>) -> Vec<Owner<'a>> {
        fn walk<'a>(
            python: &'a Python,
            owner: Owner<'a>,
            above: &mut Vec<*const Class>,
            found: &mut Vec<Owner<'a>>,
        ) {
            let own = std::ptr::from_ref(owner.class);
            if above.contains(&own) || above.len() > 9 {
                return;
            }
            found.push(owner);
            above.push(own);
            for base in python.bases(owner) {
                walk(python, base, above, found);
            }
            above.pop();
        }
        let mut all = Vec::new();
        walk(self, owner, &mut Vec::new(), &mut all);
        // A base of two others comes after both.
        let mut seen = BTreeSet::new();
        let mut line: Vec<_> = all.into_iter().rev().collect();
        line.retain(|one| seen.insert(std::ptr::from_ref(one.class)));
        line.reverse();
        line
    }
}
