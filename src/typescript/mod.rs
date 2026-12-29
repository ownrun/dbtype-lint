//! Read TypeScript types: unions, enums, lists of constants, zod and Drizzle, and the fields of
//! interfaces, classes and Drizzle tables.

pub(crate) mod body;
mod class_validator;
mod drizzle;
mod finish;
mod objects;
pub mod prisma;
mod resolve;
mod rules;
mod shape;
mod statements;
mod value;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use tree_sitter::Node;

use crate::code::{File, Literal, Source};
use crate::report::{Finding, Place};
use crate::rust::{Column, Embed};
use crate::typescript::body::Returns;
use crate::typescript::class_validator::Check;

pub use shape::{Shape, numbers, texts};
pub use value::{Value, value_of};

type FilePath = Arc<Path>;
type Members = Vec<(String, Value)>;
/// By name. Two files can use one name.
type Named<T> = BTreeMap<String, Vec<(FilePath, T)>>;

#[derive(Debug, Clone)]
struct Constant {
    value: Value,
    /// `as const`
    is_fixed: bool,
    /// `const X = 'new'`, without a type and not with `let`.
    is_exact: bool,
}

#[derive(Debug, Default)]
pub struct TypeScript<'a> {
    types: Named<Shape>,
    constants: Named<Constant>,
    /// The members with their values.
    enums: Named<Members>,
    places: Vec<(String, Place)>,
    /// The declarations of constants.
    sources: Named<Source<'a>>,
    /// Functions, and methods such as `Slug.parse`.
    functions: Named<(Source<'a>, Returns)>,
    /// shortcut: two classes of one name count as one. Keep both if that ever happens.
    pub classes: BTreeMap<String, Source<'a>>,
    rows: Vec<Row>,
    /// `interface Database { orders: OrderTable }` of Kysely.
    tables: BTreeMap<String, String>,
    pub findings: Vec<Finding>,
}

#[derive(Debug)]
struct Row {
    name: String,
    place: Place,
    table: Option<String>,
    columns: Vec<(Column, Shape)>,
    /// By the position of the column.
    checks: BTreeMap<usize, Vec<Check>>,
    /// What comes after `extends`.
    bases: Vec<Embed>,
    /// The names of getters, setters and fields in the constructor.
    covers: Vec<String>,
}

/// `z.enum([...]).options` and `pgEnum('state', [...]).enumValues`
const LISTS: &[&str] = &["options", "enumValues"];

impl<'a> TypeScript<'a> {
    /// The one in the same file, or the only one.
    ///
    /// shortcut: a name from another package that these files also use is taken for theirs. Read the
    /// `import` lines if that ever happens.
    fn one<'b, T>(all: &'b Named<T>, name: &str, path: &FilePath) -> Option<&'b (FilePath, T)> {
        let found = all.get(name)?;
        let mut near = found.iter().filter(|(own, _)| own == path);
        match (near.next(), near.next(), &found[..]) {
            (Some(only), None, _) | (None, _, [only]) => Some(only),
            _ => None,
        }
    }

    pub fn source(&self, name: &str, path: &FilePath) -> Option<Source<'a>> {
        Self::one(&self.sources, name, path).map(|(_, source)| *source)
    }

    pub fn function(&self, name: &str, path: &FilePath) -> Option<&(Source<'a>, Returns)> {
        Self::one(&self.functions, name, path).map(|(_, function)| function)
    }

    /// The value of an expression in a function.
    pub fn constant(&self, file: File<'_>, node: Node<'_>) -> Option<Literal> {
        self.literal(&value_of(file, node), file.path, 0)
    }

    pub fn constant_of(&self, value: &Value, path: &FilePath) -> Option<Literal> {
        self.literal(value, path, 0)
    }
}

pub fn part<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.child_by_field_name(name)
}
