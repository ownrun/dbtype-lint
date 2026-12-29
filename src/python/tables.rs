//! Find the tables of SQLAlchemy, with the columns that a class gets from its bases.

use std::collections::BTreeSet;

use crate::python::Python;
use crate::python::columns::{Field, Types};
use crate::python::modules::{Module, Owner};
use crate::python::tree::{Attribute, Call, Expr};
use crate::report::Place;
use crate::rust::{Column, Definition, RustType};

/// The table of a class.
enum Table {
    /// It is only the base of others.
    None,
    Named(String),
    /// The one of a base class, which has the other columns.
    Shared(String),
    /// Code makes the name, so only the one of the class is known.
    Made,
    /// It could be any.
    Unclear,
}

/// The name that Flask-SQLAlchemy gives to the table of `OrderItem`: `order_item`.
fn snake(name: &str) -> String {
    let all: Vec<_> = name.chars().collect();
    let mut found = String::new();
    for (at, c) in all.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|at| all.get(at));
        let is_start = before.is_some_and(|c| c.is_lowercase() || c.is_ascii_digit());
        let is_word = at > 0 && all.get(at + 1).is_some_and(|c| c.is_lowercase());
        if c.is_uppercase() && (is_start || is_word) {
            found.push('_');
        }
        found.extend(c.to_lowercase());
    }
    found
}

/// The call that makes a column, also in `deferred(...)`.
fn column_call(value: &Expr) -> Option<&Call> {
    let Expr::Call(call) = value else {
        return None;
    };
    match call.last() {
        "Column" | "mapped_column" => Some(call),
        "deferred" | "column_property" => call.placed().next().and_then(column_call),
        _ => None,
    }
}

/// `Status` in `Mapped[Status]`.
fn mapped(attribute: &Attribute) -> Option<&Expr> {
    match attribute.ty.as_ref()? {
        Expr::Of(name, all) if name.last().is_some_and(|last| last == "Mapped") => all.first(),
        _ => None,
    }
}

fn is_column(attribute: &Attribute) -> bool {
    match &attribute.value {
        Some(value) => column_call(value).is_some(),
        None => mapped(attribute).is_some(),
    }
}

fn row(name: &str, place: Place, table: Option<String>, columns: Vec<Column>) -> RustType {
    // The columns are complete, also with those of base classes.
    let (embeds, covers) = (Vec::new(), Vec::new());
    let definition = Definition::Row {
        table,
        columns,
        embeds,
        covers,
    };
    RustType::new(name.to_owned(), place, definition)
}

impl Python {
    fn table(&self, owner: Owner<'_>) -> Table {
        let class = owner.class;
        let is_abstract = |one: &Attribute| {
            one.name == "__abstract__" && matches!(one.value, Some(Expr::Flag(true)))
        };
        let is_base = |one: Owner<'_>| one.class.attributes.iter().any(is_abstract);
        if is_base(owner) {
            return Table::None;
        }
        let mut open = vec![(owner, 0_u8)];
        while let Some((one, depth)) = open.pop() {
            let mut all = one.class.attributes.iter();
            let named = all.find(|one| one.name == "__tablename__");
            if let Some((named, value)) = named.and_then(|one| Some((one, one.value.as_ref()?))) {
                return match self.follow(one.module, value, 0).1 {
                    // The base of others, which get a table each.
                    _ if named.is_declared && depth == 0 => Table::None,
                    Expr::Text(name) if depth > 0 && !named.is_declared && !is_base(one) => {
                        Table::Shared(name.clone())
                    }
                    Expr::Text(name) => Table::Named(name.clone()),
                    Expr::Call(call) if call.name[..] == ["cls", "__name__", "lower"] => {
                        Table::Named(class.name.to_lowercase())
                    }
                    _ if named.is_declared => Table::Made,
                    _ => Table::Unclear,
                };
            }
            // The first base counts most.
            if depth < 9 {
                let bases: Vec<_> = self.bases(one).map(|base| (base, depth + 1)).collect();
                open.extend(bases.into_iter().rev());
            }
        }
        // `db.Model` of Flask-SQLAlchemy. `models.Model` is the one of Django.
        let is_flask = |base: &Expr| match base {
            Expr::Name(name) => {
                matches!(&name[..], [first, last] if last == "Model" && first != "models")
            }
            _ => false,
        };
        match class.bases.iter().any(is_flask) && class.attributes.iter().any(is_column) {
            true => Table::Named(snake(&class.name)),
            false => Table::None,
        }
    }

    /// The attributes of a class and of its bases, as far as they are for the same table.
    fn attributes<'a>(
        &'a self,
        owner: Owner<'a>,
        depth: u8,
        seen: &mut BTreeSet<&'a str>,
        found: &mut Vec<(Owner<'a>, &'a Attribute)>,
    ) {
        for one in &owner.class.attributes {
            if seen.insert(&one.name) {
                found.push((owner, one));
            }
        }
        seen.extend(owner.class.methods.iter().map(String::as_str));
        if depth > 9 {
            return;
        }
        for base in self.bases(owner) {
            if matches!(self.table(base), Table::None) {
                self.attributes(base, depth + 1, seen, found);
            }
        }
    }

    /// Whether a base class has a column of this name.
    fn is_in_bases(&self, owner: Owner<'_>, name: &str, depth: u8) -> bool {
        let is_it = |one: &Attribute| one.name == name && is_column(one);
        let mut all = self.bases(owner);
        depth < 9
            && all.any(|base| {
                !matches!(self.table(base), Table::None) && base.class.attributes.iter().any(is_it)
                    || self.is_in_bases(base, name, depth + 1)
            })
    }

    /// The columns of a class that SQLAlchemy maps to a table.
    pub(super) fn model(&self, owner: Owner<'_>, types: &mut Types) -> Option<RustType> {
        let class = owner.class;
        let own = class.attributes.iter().find(|one| one.name == "__table__");
        if let Some(own) = own {
            return match &own.value {
                Some(Expr::Call(call)) if call.last() == "Table" => {
                    self.core_table(owner.module, &class.name, call, types)
                }
                _ => None,
            };
        }
        let table = match self.table(owner) {
            Table::None | Table::Unclear => return None,
            Table::Named(name) | Table::Shared(name) => Some(name),
            Table::Made => None,
        };
        let is_shared = matches!(self.table(owner), Table::Shared(_));
        let mut all = Vec::new();
        self.attributes(owner, 0, &mut BTreeSet::new(), &mut all);
        let columns = all.iter().filter(|(_, one)| is_column(one));
        // Classes that share a table say more about a column of the first one, but only for their rows.
        let is_known = |one: &Attribute| is_shared && self.is_in_bases(owner, &one.name, 0);
        let columns = columns.filter(|(_, one)| !is_known(one));
        let columns = columns.filter_map(|(owner, one)| {
            let field = Field {
                module: owner.module,
                label: format!("{}.{}", owner.class.name, one.name),
                name: Some(&one.name),
                place: one.place.clone(),
                ty: mapped(one),
                call: one.value.as_ref().and_then(column_call),
                is_certain: table.is_some(),
            };
            let mut column = self.column(&field, types)?;
            // The rows of the other classes have NULL there.
            if is_shared {
                column.native.takes_null = None;
            }
            Some(column)
        });
        let columns: Vec<_> = columns.collect();
        let place = class.place.clone();
        (!columns.is_empty()).then(|| row(&class.name, place, table, columns))
    }

    /// `orders = Table("orders", metadata, Column("id", Integer))`
    pub(super) fn core_table(
        &self,
        module: &Module,
        name: &str,
        call: &Call,
        types: &mut Types,
    ) -> Option<RustType> {
        let Expr::Text(table) = self.follow(module, call.placed().next()?, 0).1 else {
            return None;
        };
        let columns = call.placed().filter_map(column_call);
        let columns = columns.filter_map(|one| {
            let field = Field {
                module,
                label: String::new(),
                name: None,
                place: one.place.clone(),
                ty: None,
                call: Some(one),
                is_certain: true,
            };
            let mut column = self.column(&field, types)?;
            column.field = format!("{name}.{}", column.name);
            Some(column)
        });
        let columns: Vec<_> = columns.collect();
        let place = call.place.clone();
        (!columns.is_empty()).then(|| row(name, place, Some(table.clone()), columns))
    }
}
