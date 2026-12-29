//! Read Go types: named types with their constants and checks, and the fields of structs.

mod body;
mod constants;
mod fields;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, Literal, Source, children};
use crate::go::body::{Body, Returns};
use crate::go::constants::Constant;
use crate::go::fields::{Imports, Struct, fields, imports};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks;
use crate::values::rule::Rule;

pub use crate::go::constants::{Value, value_of};

/// What stands behind the name of a type.
#[derive(Debug, Clone)]
enum Base {
    All(Values),
    /// Such as `[32]byte`, where the type is the rule.
    Exactly(Values),
    Name(String),
    Other,
}

#[derive(Debug, Default)]
pub struct Package<'a> {
    types: Vec<(String, Base, Place)>,
    constants: Vec<Constant>,
    /// By type and name, with the body without spaces.
    bodies: BTreeMap<(String, String), String>,
    /// By type, if it is a method, and name.
    pub functions: BTreeMap<(String, String), (Source<'a>, Returns)>,
    pub variables: BTreeMap<String, Source<'a>>,
    rows: Vec<Struct>,
}

/// The module that a `go.mod` names, to find the folder of an import.
#[derive(Debug)]
struct Module {
    name: String,
    folder: PathBuf,
}

impl Module {
    fn of(folder: &Path) -> Option<Self> {
        let folder = folder.canonicalize().ok()?;
        let mut above = folder.ancestors();
        let (folder, text) = above.find_map(|folder| {
            let text = std::fs::read_to_string(folder.join("go.mod")).ok()?;
            Some((folder.to_owned(), text))
        })?;
        let name = text.lines().find_map(|line| line.strip_prefix("module "))?;
        let name = name.split("//").next()?.trim().trim_matches('"').to_owned();
        Some(Self { name, folder })
    }

    /// The folder of an import, if it is in this module.
    fn folder(&self, import: &str) -> Option<String> {
        let rest = import.strip_prefix(&self.name)?;
        let rest = match rest.strip_prefix('/') {
            Some(rest) => rest,
            None if rest.is_empty() => rest,
            None => return None,
        };
        Some(
            self.folder
                .join(rest)
                .components()
                .as_path()
                .to_str()?
                .to_owned(),
        )
    }
}

/// A folder is a package.
#[derive(Debug, Default)]
pub struct Go<'a> {
    packages: BTreeMap<PathBuf, Package<'a>>,
    /// By folder.
    modules: BTreeMap<PathBuf, Option<Module>>,
    pub findings: Vec<Finding>,
}

/// The type of the parameter, if there is only one.
pub fn only_input(node: Node<'_>) -> Option<Node<'_>> {
    let [input] = children(node.child_by_field_name("parameters")?)[..] else {
        return None;
    };
    // `a, b string` has one type.
    let names = input
        .children_by_field_name("name", &mut input.walk())
        .count();
    input.child_by_field_name("type").filter(|_| names < 2)
}

/// All values of a type of Go.
pub fn basic(name: &str) -> Option<Values> {
    let number = |bits: u32, is_signed: bool| {
        let half = 1_i128 << (bits - 1);
        let (from, to) = if is_signed {
            (-half, half - 1)
        } else {
            (0, half + (half - 1))
        };
        Some(Values::Number(Amounts::new([(from, to)])))
    };
    match name {
        "string" => Some(Values::Text(Rule::any())),
        "[]byte" => Some(Values::Bytes(Bytes::any())),
        "int8" => number(8, true),
        "int16" => number(16, true),
        "int32" | "rune" => number(32, true),
        "int" | "int64" => number(64, true),
        "uint8" | "byte" => number(8, false),
        "uint16" => number(16, false),
        "uint32" => number(32, false),
        "uint" | "uint64" => number(64, false),
        _ => None,
    }
}

impl<'a> Go<'a> {
    pub fn read(&mut self, path: &'a Arc<Path>, text: &'a str) {
        let file = File { path, text };
        let Some(tree) = file.parse(&tree_sitter_go::LANGUAGE.into()) else {
            return;
        };
        let imports = imports(file, tree.root_node());
        let folder = path.parent().unwrap_or(path).to_owned();
        let module = self.modules.entry(folder.clone());
        let module = module.or_insert_with(|| Module::of(&folder)).as_ref();
        let package = self.packages.entry(folder).or_default();
        let known = package.rows.len();
        for node in children(tree.root_node()) {
            if node.has_error() {
                let is_about_types = match node.kind() {
                    "type_declaration" | "const_declaration" => true,
                    // A part of a function is not.
                    "ERROR" => ["type ", "const "]
                        .iter()
                        .any(|word| file.text(node).starts_with(word)),
                    _ => false,
                };
                if is_about_types {
                    self.findings.push(file.unread(node, Language::Go));
                }
                continue;
            }
            match node.kind() {
                "type_declaration" => children(node)
                    .into_iter()
                    .for_each(|spec| package.read_type(file, &imports, spec)),
                "const_declaration" => package.read_constants(file, node),
                "var_declaration" => package.read_variables(file, node),
                "method_declaration" | "function_declaration" => package.read_function(file, node),
                _ => {}
            }
        }
        let rows = package.rows.iter_mut().skip(known);
        for import in rows.flat_map(|row| &mut row.embeds) {
            let import = &mut import.package;
            *import = import.take().map(|import| {
                let folder = module.and_then(|module| module.folder(&import));
                folder.unwrap_or_default()
            });
        }
    }

    /// The types of all files.
    pub fn finish(self) -> (Vec<RustType>, Vec<Finding>) {
        let types = self.packages.into_values().flat_map(Package::finish);
        (types.collect(), self.findings)
    }
}

impl<'a> Package<'a> {
    fn read_type(&mut self, file: File<'a>, imports: &Imports, spec: Node<'_>) {
        let (Some(name), Some(ty)) = (
            spec.child_by_field_name("name"),
            spec.child_by_field_name("type"),
        ) else {
            return;
        };
        let place = file.place(name);
        let name = file.text(name).to_owned();
        if ty.kind() == "struct_type" {
            return self.rows.push(fields(file, imports, (name, place), ty));
        }
        let text = file.text(ty);
        let base = match (basic(text), ty.kind()) {
            (Some(values), _) => Base::All(values),
            (_, "type_identifier") => Base::Name(text.to_owned()),
            (_, "array_type") if text.ends_with("]byte") => {
                let length = ty.child_by_field_name("length");
                match length.map(|length| value_of(file, length)) {
                    Some(Value::Literal(Literal::Number(length))) => {
                        Base::Exactly(Values::Bytes(Bytes::length(&Amounts::one(length))))
                    }
                    _ => Base::Other,
                }
            }
            _ => Base::Other,
        };
        self.types.push((name, base, place));
    }

    fn read_variables(&mut self, file: File<'a>, node: Node<'_>) {
        let range = node.range();
        let specs = children(node).into_iter().flat_map(|one| match one.kind() {
            "var_spec_list" => children(one),
            _ => vec![one],
        });
        for name in specs.filter_map(|spec| spec.child_by_field_name("name")) {
            let name = file.text(name).to_owned();
            self.variables.insert(name, Source { file, range });
        }
    }

    fn read_function(&mut self, file: File<'a>, node: Node<'_>) {
        let part = |name: &str| node.child_by_field_name(name);
        let (Some(name), Some(body)) = (part("name"), part("body")) else {
            return;
        };
        let owner = part("receiver").map_or("", |receiver| {
            let words = file.text(receiver).trim_matches(['(', ')']);
            words.rsplit([' ', '*']).next().unwrap_or_default()
        });
        let key = (owner.to_owned(), file.text(name).to_owned());
        if !owner.is_empty() {
            let body = file.text(body).split_whitespace().collect();
            self.bodies.insert(key.clone(), body);
        }
        let returns = part("result").and_then(|result| Returns::new(file.text(result)));
        // Others get the value from somewhere else, such as the database.
        let takes_value = || only_input(node).is_some_and(|ty| basic(file.text(ty)).is_some());
        if let Some(returns) =
            returns.filter(|returns| !matches!(returns, Returns::Made { .. }) || takes_value())
        {
            let range = node.range();
            self.functions
                .insert(key, (Source { file, range }, returns));
        }
    }

    /// The values that a type can hold, and whether that is its rule.
    fn base(&self, base: &Base, depth: u8) -> Option<(Values, bool)> {
        match base {
            Base::All(values) => Some((values.clone(), false)),
            Base::Exactly(values) => Some((values.clone(), true)),
            Base::Name(name) if depth < 20 => {
                let found = self.types.iter().find(|(own, ..)| own == name);
                self.base(&found?.1, depth + 1)
            }
            Base::Name(_) | Base::Other => None,
        }
    }

    fn finish(self) -> Vec<RustType> {
        let mut found = Vec::new();
        for (name, base, place) in &self.types {
            let Some((base, is_rule)) = self.base(base, 0) else {
                continue;
            };
            let definition = if self.writes_by_hand(name) {
                Definition::ByHand
            } else if is_rule {
                Definition::Given(Ok(Reading::exact(base)))
            } else {
                self.values(name, &base)
            };
            found.push(RustType::new(name.clone(), place.clone(), definition));
        }
        for row in &self.rows {
            for (column, reading) in &row.ruled {
                let definition = Definition::Given(reading.clone());
                let place = column.place.clone();
                found.push(RustType::new(column.field.clone(), place, definition));
            }
            let method = self.bodies.get(&(row.name.clone(), "TableName".to_owned()));
            let table = row.table.clone().or_else(|| {
                let text = method?.strip_prefix("{return\"")?.strip_suffix("\"}")?;
                Some(text.to_owned())
            });
            // A struct has several columns, such as `status.code`.
            let is_column = |one: &&Column| match &one.holds {
                _ if !row.unnamed.contains(&one.field) => true,
                Holds::Named {
                    name,
                    package: None,
                } => self.types.iter().any(|(own, ..)| own == name),
                _ => false,
            };
            let columns = row.columns.iter().filter(is_column);
            let definition = match self.wrapper(row) {
                Some(definition) if table.is_none() => definition,
                _ => Definition::Row {
                    table,
                    columns: columns.cloned().collect(),
                    embeds: row.embeds.clone(),
                    covers: row.covers.clone(),
                },
            };
            found.push(RustType::new(
                row.name.clone(),
                row.place.clone(),
                definition,
            ));
        }
        found
    }

    /// `type Slug struct { value string }`, if a function checks the text.
    fn wrapper(&self, row: &Struct) -> Option<Definition> {
        let [column] = &row.columns[..] else {
            return None;
        };
        let (_, field) = column.field.split_once('.')?;
        let is_hidden = field.starts_with(|c: char| c.is_lowercase() || c == '_');
        let Holds::Basic(base) = &column.holds else {
            return None;
        };
        let reading = self.checked(&row.name, Some(field), base)?;
        is_hidden.then_some(if self.writes_by_hand(&row.name) {
            Definition::ByHand
        } else {
            Definition::Given(reading)
        })
    }

    /// What the functions let through that make the type, or else its own method that checks it.
    fn checked(
        &self,
        ty: &str,
        field: Option<&str>,
        base: &Values,
    ) -> Option<Result<Reading, Unreadable>> {
        let read = |source: Source<'_>, returns: &Returns| {
            let mut body = Body::new(self, source.file, ty, field);
            let (steps, input, place) = body.steps(source, returns)?;
            checks::reading(
                &steps,
                (&input.unwrap_or_else(|| base.clone()), base),
                &place,
            )
        };
        let makers = self.functions.iter().filter(|((owner, _), (_, returns))| {
            owner.is_empty() && matches!(returns, Returns::Made { ty: made, .. } if made == ty)
        });
        let made: Vec<_> = makers
            .map(|(_, (source, how))| read(*source, how))
            .collect();
        if !made.is_empty() {
            let all = made.into_iter().collect::<Result<Vec<_>, _>>();
            return all
                .map(|all| all.into_iter().reduce(Reading::or))
                .transpose();
        }
        ["Validate", "Valid", "IsValid"].iter().find_map(|name| {
            let (source, returns) = self.functions.get(&(ty.to_owned(), (*name).to_owned()))?;
            Some(read(*source, returns))
        })
    }

    /// `Value` of `driver.Valuer` can write other texts than the constants.
    fn writes_by_hand(&self, ty: &str) -> bool {
        let writers = [
            "Value",
            "TextValue",
            "Int64Value",
            "EncodeText",
            "EncodeBinary",
            "GormValue",
        ];
        writers.iter().any(|name| {
            let body = self.bodies.get(&(ty.to_owned(), (*name).to_owned()));
            body.is_some_and(|body| {
                let made = body
                    .strip_prefix("{return")
                    .and_then(|body| body.strip_suffix("),nil}"));
                let is_plain =
                    made.and_then(|made| made.split_once('('))
                        .is_some_and(|(kind, value)| {
                            ["string", "int64"].contains(&kind)
                                && value
                                    .trim_start_matches('*')
                                    .chars()
                                    .all(char::is_alphanumeric)
                        });
                *name != "Value" || !is_plain
            })
        })
    }
}
