//! Find the tables of SQLAlchemy, with the columns that a class gets from its bases.

use std::collections::BTreeSet;

use crate::python::Python;
use crate::python::columns::{Field, Types};
use crate::python::modules::{Module, Owner};
use crate::python::tree::{Attribute, Call, Class, Expr};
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
pub(super) fn column_call(value: &Expr) -> Option<&Call> {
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

pub(super) fn row(
    name: &str,
    place: Place,
    table: Option<String>,
    columns: Vec<Column>,
) -> RustType {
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

/// `db.Model` of Flask-SQLAlchemy. `models.Model` is the one of Django.
fn is_flask(base: &Expr) -> bool {
    match base {
        Expr::Name(name) => {
            matches!(&name[..], [first, last] if last == "Model" && first != "models")
        }
        _ => false,
    }
}

fn is_key(attribute: &Attribute) -> bool {
    let call = attribute.value.as_ref().and_then(column_call);
    let key = call.and_then(|call| call.named("primary_key"));
    matches!(key, Some(Expr::Flag(true)))
}

fn is_abstract(class: &Class) -> bool {
    class
        .attributes
        .iter()
        .any(|one| one.name == "__abstract__" && matches!(one.value, Some(Expr::Flag(true))))
}

impl Python {
    /// `depth` stops at classes that are their own bases.
    fn table(&self, owner: Owner<'_>, depth: u8) -> Table {
        let class = owner.class;
        if is_abstract(class) {
            return Table::None;
        }
        if depth > 9 {
            return Table::Unclear;
        }
        let named = self.named_table(owner);
        let line = self.line(owner);
        let mut bases = line.iter().flat_map(|one| &one.class.bases);
        if !matches!(named, Table::None | Table::Shared(_)) || !bases.any(is_flask) {
            return named;
        }
        // Flask-SQLAlchemy gives a name to each class with a key of its own.
        let all = self.attributes(owner, depth + 1);
        if all.iter().any(|(_, one)| is_key(one)) {
            return Table::Named(snake(&class.name));
        }
        if matches!(named, Table::Shared(_)) {
            return named;
        }
        let bases = self.bases(owner).map(|base| self.table(base, depth + 1));
        let mut bases = bases.filter(|table| !matches!(table, Table::None));
        match bases.next() {
            Some(Table::Named(name) | Table::Shared(name)) => Table::Shared(name),
            Some(_) => Table::Unclear,
            None if class.attributes.iter().any(is_column) => Table::Named(snake(&class.name)),
            None => Table::None,
        }
    }

    /// The table by the `__tablename__` of the class or of a base.
    fn named_table(&self, owner: Owner<'_>) -> Table {
        for one in self.line(owner) {
            let is_own = std::ptr::eq(one.class, owner.class);
            let mut all = one.class.attributes.iter();
            if all.any(|one| one.name == "__table__") {
                return Table::Unclear;
            }
            let mut all = one.class.attributes.iter();
            let named = all.find(|one| one.name == "__tablename__");
            let Some((named, value)) = named.and_then(|one| Some((one, one.value.as_ref()?)))
            else {
                continue;
            };
            return match self.follow(one.module, value, 0).1 {
                // The base of others, which get a table each.
                _ if named.is_declared && is_own => Table::None,
                Expr::Text(name) if !is_own && !named.is_declared && !is_abstract(one.class) => {
                    Table::Shared(name.clone())
                }
                Expr::Text(name) => Table::Named(name.clone()),
                Expr::Call(call) if call.name[..] == ["cls", "__name__", "lower"] => {
                    Table::Named(owner.class.name.to_lowercase())
                }
                _ if named.is_declared => Table::Made,
                _ => Table::Unclear,
            };
        }
        Table::None
    }

    /// `{"schema": "app"}` in `__table_args__`, also at the end of a tuple.
    fn schema(&self, module: &Module, arguments: &Expr) -> Option<String> {
        match self.follow(module, arguments, 0) {
            (module, Expr::List(all)) => self.schema(module, all.last()?),
            (module, Expr::Map(all)) => {
                let mut all = all.iter();
                let is_it = |key: &Expr| matches!(key, Expr::Text(key) if key == "schema");
                let (_, value) = all.find(|(key, _)| is_it(key))?;
                self.text(module, value)
            }
            _ => None,
        }
    }

    fn text(&self, module: &Module, value: &Expr) -> Option<String> {
        match self.follow(module, value, 0).1 {
            Expr::Text(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// The name of the table, with its schema if the code says it.
    pub(super) fn in_schema(&self, owner: Owner<'_>, name: String, is_shared: bool) -> String {
        let line = self.line(owner).into_iter();
        // The table of a base has arguments of its own.
        let mut line = line.filter(|one| {
            let is_own = std::ptr::eq(one.class, owner.class);
            is_own || is_shared || matches!(self.table(*one, 0), Table::None)
        });
        let schema = line.find_map(|one| {
            let mut all = one.class.attributes.iter();
            let own = all.find(|one| one.name == "__table_args__")?;
            Some(self.schema(one.module, own.value.as_ref()?))
        });
        match schema.flatten() {
            Some(schema) => format!("{schema}.{name}"),
            None => name,
        }
    }

    /// The attributes of a class and of its bases, as far as they are for the same table.
    fn attributes<'a>(&'a self, owner: Owner<'a>, depth: u8) -> Vec<(Owner<'a>, &'a Attribute)> {
        let (mut seen, mut others) = (BTreeSet::new(), BTreeSet::new());
        let mut found = Vec::new();
        for one in self.line(owner) {
            let is_own = std::ptr::eq(one.class, owner.class);
            // The table of a base has the columns of all bases of that one too.
            if !is_own && !matches!(self.table(one, depth + 1), Table::None) {
                let all = self.line(one).into_iter();
                others.extend(all.map(|one| std::ptr::from_ref(one.class)));
            }
            let is_other = others.contains(&std::ptr::from_ref(one.class));
            for attribute in &one.class.attributes {
                if seen.insert(attribute.name.as_str()) && !is_other {
                    found.push((one, attribute));
                }
            }
            seen.extend(one.class.methods.iter().map(String::as_str));
        }
        found
    }

    /// Whether a base class has a column of this name.
    fn is_in_bases(&self, owner: Owner<'_>, name: &str, depth: u8) -> bool {
        let is_it = |one: &Attribute| one.name == name && is_column(one);
        let mut all = self.bases(owner);
        depth < 9
            && all.any(|base| {
                !matches!(self.table(base, 0), Table::None)
                    && base.class.attributes.iter().any(is_it)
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
        let table = self.table(owner, 0);
        let is_shared = matches!(table, Table::Shared(_));
        let table = match table {
            Table::None | Table::Unclear => return None,
            Table::Named(name) | Table::Shared(name) => {
                Some(self.in_schema(owner, name, is_shared))
            }
            Table::Made => None,
        };
        let all = self.attributes(owner, 0);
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
        let mut table = self.text(module, call.placed().next()?)?;
        if let Some(schema) = call.named("schema").and_then(|one| self.text(module, one)) {
            table = format!("{schema}.{table}");
        }
        let columns = call.placed().filter_map(column_call);
        let columns = columns.filter_map(|one| {
            let own = one.placed().next().or(one.named("name"));
            let own = own.and_then(|own| self.text(module, own));
            let field = Field {
                module,
                label: format!("{name}.{}", own.unwrap_or_default()),
                name: None,
                place: one.place.clone(),
                ty: None,
                call: Some(one),
                is_certain: true,
            };
            self.column(&field, types)
        });
        let columns: Vec<_> = columns.collect();
        let place = call.place.clone();
        (!columns.is_empty()).then(|| row(name, place, Some(table), columns))
    }
}
