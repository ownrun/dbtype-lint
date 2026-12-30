//! What all languages share: a type, its fields, and the values that it accepts.

use std::path::Path;
use std::sync::Arc;

use syn::{Block, ItemEnum, ItemStruct, Meta, Signature, Type};

use super::attributes::{embedded, found, identifier};
use crate::compare::is_table;
use crate::report::{Place, Unreadable};
use crate::stored::Native;
use crate::{Values, plain};

pub(super) type FilePath = Arc<Path>;

#[derive(Debug)]
pub enum Definition {
    Struct(ItemStruct),
    Enum(ItemEnum),
    /// All values of a type in another language.
    Given(Result<Reading, Unreadable>),
    /// The constants of a Go type. Code can make other values too.
    Constants(Values),
    /// The `choices` of a Django field, and the same with values that code can store too: the
    /// default, or an empty text. Django itself does not refuse any other.
    Choices {
        all: Values,
        more: Values,
    },
    /// A type without a rule, that holds all of these.
    Free(Values),
    /// The type of a Rust field, and what `#[validate(...)]` says about it.
    Checked(Box<Type>, Vec<Meta>),
    /// All ways in which code could write an enum of Java, Kotlin or Python.
    Ways(Vec<Values>),
    /// A method writes other texts than the constants.
    ByHand,
    /// A struct or an interface in another language.
    Row {
        table: Option<String>,
        columns: Vec<Column>,
        embeds: Vec<Embed>,
        /// Fields that are no columns, but hide one of the same name in the structs that it embeds.
        covers: Vec<String>,
    },
}

impl Definition {
    /// A type that accepts these values and no others.
    pub const fn exact(values: Values) -> Self {
        Self::Given(Ok(Reading::exact(values)))
    }

    /// A row that embeds nothing: the columns are complete.
    pub const fn row(table: Option<String>, columns: Vec<Column>) -> Self {
        Self::Row {
            table,
            columns,
            embeds: Vec::new(),
            covers: Vec::new(),
        }
    }
}

/// Another struct whose fields count as those of this one: it is embedded, or the base of a class.
#[derive(Debug, Clone)]
pub struct Embed {
    pub name: String,
    /// From where it is, if the code says so: the folder in Go, the import in TypeScript, and the
    /// first part of the path in Rust.
    pub package: Option<String>,
    /// What comes before the names of its columns.
    pub prefix: String,
    /// It can be missing, and then all its fields are.
    pub is_optional: bool,
}

/// A field in another language than Rust.
#[derive(Debug, Clone)]
pub struct Column {
    /// For messages, with its type.
    pub field: String,
    pub name: String,
    /// The code names the column. Otherwise it is the name of the field.
    pub is_explicit: bool,
    pub place: Place,
    pub holds: Holds,
    pub native: Native,
}

#[derive(Debug, Clone)]
pub enum Holds {
    Named {
        name: String,
        /// The other package that the code names. If not, a type of this file or package is meant.
        package: Option<String>,
    },
    Plain,
    /// A type of the language itself, and all its values.
    Basic(Values),
    Bool,
    Unclear(&'static str),
}

impl Holds {
    pub const UNKNOWN: Self = Self::Unclear("the linter does not know the type of this field");
    pub const LIST: Self = Self::Unclear("this field holds a list");

    /// The type of this name in a file.
    pub fn in_file(name: String, path: &Path) -> Self {
        Self::Named {
            name,
            package: Some(path.to_string_lossy().into_owned()),
        }
    }
}

#[derive(Debug)]
pub struct RustType {
    pub name: String,
    pub place: Place,
    pub(super) definition: Definition,
    pub(super) path: FilePath,
    /// Fields can hold it, but no SQL type of its name belongs to it.
    pub is_only_for_field: bool,
    /// Django has one model for a table, so a second one is for another database.
    pub is_alone: bool,
}

#[derive(Debug)]
pub(super) struct Function {
    pub(super) signature: Signature,
    pub(super) block: Block,
    pub(super) path: FilePath,
    /// Code outside of the type can call it.
    pub(super) is_public: bool,
}

/// What a Rust type accepts.
#[derive(Debug, Clone)]
pub struct Reading {
    pub values: Values,
    /// A step that the linter cannot read. The type accepts no more than `values`, maybe less.
    pub unread: Option<Unreadable>,
    /// Exactly the ASCII texts that the type accepts, if all that is unread is a length in bytes.
    pub ascii: Option<Values>,
}

impl Reading {
    pub const fn exact(values: Values) -> Self {
        Self {
            values,
            unread: None,
            ascii: None,
        }
    }

    /// Exactly the ASCII texts that the type accepts, if they are known.
    fn on_ascii(&self) -> Option<Values> {
        match self.unread {
            None => Some(self.values.and(&Values::ascii())),
            Some(_) => self.ascii.clone(),
        }
    }

    /// What a type accepts that can be made in both ways.
    pub fn or(self, other: Self) -> Self {
        let ascii = self.on_ascii().zip(other.on_ascii());
        let unread = self.unread.or(other.unread);
        Self {
            values: self.values.or(&other.values),
            ascii: ascii
                .filter(|_| unread.is_some())
                .map(|(one, two)| one.or(&two)),
            unread,
        }
    }
}

/// What a struct field holds.
#[derive(Debug, Clone, Copy)]
pub enum Held<'a> {
    Type(&'a RustType),
    /// A text, a whole number or bytes, without a rule.
    Plain,
    Bool,
    /// Why the linter cannot tell.
    Unclear(&'static str),
}

/// A field of a struct that can be a row of a table.
#[derive(Debug)]
pub struct Field<'a> {
    pub name: String,
    pub place: Place,
    pub held: Held<'a>,
    /// The name of its column in the code.
    pub column: String,
    pub native: Native,
    /// Diesel names the table, so the name of the struct does not matter.
    pub(super) is_certain: bool,
    /// The code names the table. A field of a base class can be in several.
    pub names_table: bool,
}

/// `user` and `users`, `box` and `boxes`, or `city` and `cities`.
pub(super) fn is_same_or_plural(name: &str, table: &str) -> bool {
    let is_plural = |ending: &str, plural: &str| {
        let start = name.strip_suffix(ending);
        start.is_some_and(|start| table.strip_prefix(start) == Some(plural))
    };
    name == table || is_plural("", "s") || is_plural("", "es") || is_plural("y", "ies")
}

impl RustType {
    pub fn new(name: String, place: Place, definition: Definition) -> Self {
        Self {
            name,
            path: Arc::clone(&place.path),
            place,
            definition,
            is_only_for_field: false,
            is_alone: false,
        }
    }

    /// A row whose columns are complete, also with those of base classes.
    pub fn row(name: String, place: Place, table: Option<String>, columns: Vec<Column>) -> Self {
        Self::new(name, place, Definition::row(table, columns))
    }

    pub const fn is_row(&self) -> bool {
        matches!(self.definition, Definition::Row { .. })
    }

    /// Whether an SQL type has this name. `Order$Status` in Java can be `status` or `order_status`.
    pub fn is_called(&self, sql: &str) -> bool {
        let last = self.name.rsplit('$').next().unwrap_or(&self.name);
        let mut names = [&self.name, last].into_iter();
        !self.is_only_for_field && names.any(|name| plain(name) == plain(sql))
    }

    /// Whether nothing says how code writes this enum, or a method writes it.
    pub const fn is_enum_of_code(&self) -> bool {
        matches!(self.definition, Definition::Ways(_) | Definition::ByHand)
    }

    /// Whether code can make other values than those that are known.
    pub const fn is_open(&self) -> bool {
        matches!(
            self.definition,
            Definition::Constants(_) | Definition::Choices { .. }
        )
    }

    /// The table that Diesel writes this struct to: `diesel(table_name = users)`.
    pub(super) fn table(&self) -> Option<String> {
        let Definition::Struct(item) = &self.definition else {
            return None;
        };
        let new = found(&item.attrs, ("diesel", "table_name"));
        let old = found(&item.attrs, ("table_name", ""));
        let sea = found(&item.attrs, ("sea_orm", "table_name"));
        new.iter().chain(&old).chain(&sea).find_map(identifier)
    }

    /// The structs whose fields are those of this one too.
    pub(super) fn embeds(&self) -> Vec<Embed> {
        match &self.definition {
            Definition::Row { embeds, .. } => embeds.clone(),
            Definition::Struct(item) => item.fields.iter().filter_map(embedded).collect(),
            _ => Vec::new(),
        }
    }

    /// The table that the code names.
    pub(super) fn named_table(&self) -> Option<String> {
        match &self.definition {
            Definition::Row { table, .. } => table.clone(),
            _ => self.table(),
        }
    }

    /// The name without endings such as in `OrderRow` or `OrdersTable`.
    pub(super) fn table_name(&self) -> String {
        let name = plain(&self.name);
        let ends = ["row", "table", "entity", "model", "record"];
        let mut short = ends.iter().filter_map(|end| name.strip_suffix(end));
        match short
            .next()
            .filter(|short| self.is_row() && !short.is_empty())
        {
            Some(short) => short.to_owned(),
            None => name,
        }
    }

    /// Whether the name is the one of the table, or its singular: `User` for `users`.
    pub fn is_named_after(&self, table: &str) -> bool {
        is_same_or_plural(&self.table_name(), &plain(table))
    }

    /// Whether the name is the one of the table and the column: `OrderStatus` for `orders.status`.
    pub fn is_named_after_both(&self, table: &str, column: &str) -> bool {
        // `Webhook.OrderStatus` is only the rule of that field.
        if self.name.contains('.') {
            return false;
        }
        // `Order$PaymentStatus` and `Order["paymentStatus"]` are for `orders`, not `order_payments`.
        let own = self.name.split_once(['$', '[']).map(|(_, own)| own);
        if own.is_some_and(|own| plain(own) != plain(column)) {
            return false;
        }
        let name = plain(&self.name);
        let start = name.strip_suffix(&plain(column));
        start.is_some_and(|start| !start.is_empty() && is_same_or_plural(start, &plain(table)))
    }

    /// Whether this is a struct for the rows of the table.
    pub(super) fn is_row_of(&self, table: &str) -> bool {
        match &self.definition {
            Definition::Struct(_) => match self.table() {
                Some(name) => table.rsplit('.').next() == Some(&name.to_lowercase()),
                None => self.is_named_after(table),
            },
            Definition::Row { table: own, .. } => match own {
                Some(name) => is_table(name, table),
                None => self.is_named_after(table),
            },
            _ => false,
        }
    }
}
