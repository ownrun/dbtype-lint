//! Read Go types: named types with their constants, and the fields of structs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tree_sitter::Node;

use crate::code::{File, Language, Literal, children, unescaped, values_of};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, RustType};

/// The value of a constant, before the other files are read.
#[derive(Debug, Clone)]
enum Value {
    Literal(Literal),
    Iota,
    Name(String),
    /// `Status("new")`
    Made(String, Box<Value>),
    Binary(char, Box<Value>, Box<Value>),
    /// `1 << iota` is for numbers that are added up.
    Shift,
    Unknown,
}

#[derive(Debug, Clone)]
struct Constant {
    name: String,
    ty: Option<String>,
    value: Value,
    iota: i128,
    place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    Text,
    Number,
    Other,
}

#[derive(Debug, Default)]
struct Package {
    types: Vec<(String, Base, Place)>,
    constants: Vec<Constant>,
    /// By type and name, with the body without spaces.
    methods: BTreeMap<(String, String), String>,
    rows: Vec<(String, Place, Option<String>, Vec<Column>)>,
}

/// A folder is a package.
#[derive(Debug, Default)]
pub struct Go {
    packages: BTreeMap<PathBuf, Package>,
    pub findings: Vec<Finding>,
}

const TEXTS: &[&str] = &["string"];
const NUMBERS: &[&str] = &[
    "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64",
    "byte", "rune",
];
/// Types of `database/sql`, `pgtype` and `guregu/null`.
const PLAIN: &[&str] = &[
    "NullString",
    "NullInt16",
    "NullInt32",
    "NullInt64",
    "NullByte",
    "Text",
    "Int2",
    "Int4",
    "Int8",
    "String",
    "Int",
    "RawBytes",
];
const UNKNOWN: &str = "the linter does not know the type of this field";
const LIST: &str = "this field holds a list";

impl Go {
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let file = File { path, text };
        let Some(tree) = file.parse(&tree_sitter_go::LANGUAGE.into()) else {
            return;
        };
        let folder = path.parent().unwrap_or(path).to_owned();
        let package = self.packages.entry(folder).or_default();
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
                    .for_each(|spec| package.read_type(file, spec)),
                "const_declaration" => package.read_constants(file, node),
                "method_declaration" => package.read_method(file, node),
                _ => {}
            }
        }
    }

    /// The types of all files.
    pub fn finish(self) -> (Vec<RustType>, Vec<Finding>) {
        let types = self.packages.into_values().flat_map(Package::finish);
        (types.collect(), self.findings)
    }
}

impl Package {
    fn read_type(&mut self, file: File<'_>, spec: Node<'_>) {
        let (Some(name), Some(ty)) = (
            spec.child_by_field_name("name"),
            spec.child_by_field_name("type"),
        ) else {
            return;
        };
        let place = file.place(name);
        let name = file.text(name).to_owned();
        if ty.kind() == "struct_type" {
            let (table, columns) = fields(file, &name, ty);
            return self.rows.push((name, place, table, columns));
        }
        let base = match file.text(ty) {
            text if TEXTS.contains(&text) => Base::Text,
            text if NUMBERS.contains(&text) => Base::Number,
            _ => Base::Other,
        };
        self.types.push((name, base, place));
    }

    fn read_constants(&mut self, file: File<'_>, node: Node<'_>) {
        // A line without a value repeats the one before.
        let mut before: (Option<String>, Vec<Value>) = (None, Vec::new());
        let specs = children(node).into_iter();
        let specs = specs.filter(|spec| spec.kind() == "const_spec");
        for (iota, spec) in (0..).zip(specs) {
            if let Some(value) = spec.child_by_field_name("value") {
                let ty = spec.child_by_field_name("type");
                let values = children(value).into_iter().map(|one| value_of(file, one));
                before = (
                    ty.map(|ty| file.text(ty).to_owned()),
                    values.collect::<Vec<_>>(),
                );
            }
            let mut cursor = spec.walk();
            let names = spec.children_by_field_name("name", &mut cursor);
            let names: Vec<_> = names.filter(|name| name.is_named()).collect();
            for (at, name) in names.into_iter().enumerate() {
                self.constants.push(Constant {
                    name: file.text(name).to_owned(),
                    ty: before.0.clone(),
                    value: before.1.get(at).cloned().unwrap_or(Value::Unknown),
                    iota,
                    place: file.place(name),
                });
            }
        }
    }

    fn read_method(&mut self, file: File<'_>, node: Node<'_>) {
        let part = |name: &str| node.child_by_field_name(name);
        let (Some(receiver), Some(name), Some(body)) =
            (part("receiver"), part("name"), part("body"))
        else {
            return;
        };
        let owner = file.text(receiver).trim_matches(['(', ')']);
        let owner = owner.rsplit([' ', '*']).next().unwrap_or_default();
        let key = (owner.to_owned(), file.text(name).to_owned());
        self.methods
            .insert(key, file.text(body).split_whitespace().collect());
    }

    fn finish(self) -> Vec<RustType> {
        let mut found = Vec::new();
        for (name, base, place) in &self.types {
            let definition = match base {
                Base::Other => continue,
                _ if self.writes_by_hand(name) => Definition::ByHand,
                _ => self.values(name),
            };
            found.push(RustType::new(name.clone(), place.clone(), definition));
        }
        for (name, place, table, columns) in &self.rows {
            let key = (name.clone(), "TableName".to_owned());
            let method = self.methods.get(&key).and_then(|body| {
                let text = body.strip_prefix("{return\"")?.strip_suffix("\"}")?;
                Some(text.to_owned())
            });
            let definition = Definition::Row {
                table: table.clone().or(method),
                columns: columns.clone(),
            };
            found.push(RustType::new(name.clone(), place.clone(), definition));
        }
        found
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
            let body = self.methods.get(&(ty.to_owned(), (*name).to_owned()));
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

    fn values(&self, ty: &str) -> Definition {
        let own = |constant: &&Constant| constant.name != "_" && self.type_of(constant) == Some(ty);
        let constants: Vec<_> = self.constants.iter().filter(own).collect();
        let is_flag = |constant: &&Constant| matches!(constant.value, Value::Shift);
        if constants.is_empty() || constants.iter().any(is_flag) {
            return Definition::Free;
        }
        let mut all = BTreeSet::new();
        for constant in constants {
            let refuse = |what: &str| {
                Definition::Given(Err(Unreadable {
                    what: what.to_owned(),
                    place: constant.place.clone(),
                }))
            };
            let Some(value) = self.literal(&constant.value, constant.iota, 0) else {
                return refuse("cannot read this constant");
            };
            // `StatusCount` at the end of a list is no status.
            let name = constant.name.to_lowercase();
            let is_count = ["count", "max", "end", "limit", "sentinel"]
                .iter()
                .any(|end| name.ends_with(end))
                || name.starts_with("num")
                || name.starts_with("max");
            if is_count && matches!(value, Literal::Number(_)) {
                return refuse("cannot tell if this constant is a value or a limit");
            }
            all.insert(value);
        }
        match values_of(&all) {
            Some(values) => Definition::Constants(values),
            None => Definition::Free,
        }
    }

    fn type_of<'a>(&'a self, constant: &'a Constant) -> Option<&'a str> {
        match (&constant.ty, &constant.value) {
            (Some(ty), _) | (None, Value::Made(ty, _)) => Some(ty),
            _ => None,
        }
    }

    fn literal(&self, value: &Value, iota: i128, depth: u8) -> Option<Literal> {
        // Go refuses constants that use each other, but the linter also gets code with mistakes.
        if depth > 20 {
            return None;
        }
        match value {
            Value::Literal(literal) => Some(literal.clone()),
            Value::Iota => Some(Literal::Number(iota)),
            Value::Name(name) => {
                let mut found = self.constants.iter().filter(|one| one.name == *name);
                let found = found.next()?;
                self.literal(&found.value, found.iota, depth + 1)
            }
            Value::Made(_, inner) => self.literal(inner, iota, depth + 1),
            Value::Binary(op, left, right) => {
                let left = self.literal(left, iota, depth + 1)?;
                match (left, self.literal(right, iota, depth + 1)?) {
                    (Literal::Number(a), Literal::Number(b)) => Some(Literal::Number(match op {
                        '+' => a.checked_add(b)?,
                        '-' => a.checked_sub(b)?,
                        '*' => a.checked_mul(b)?,
                        _ => return None,
                    })),
                    (Literal::Text(a), Literal::Text(b)) if *op == '+' => {
                        Some(Literal::Text(a + &b))
                    }
                    _ => None,
                }
            }
            Value::Shift | Value::Unknown => None,
        }
    }
}

fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node);
    let inner = |name: &str| {
        let node = node.child_by_field_name(name);
        Box::new(node.map_or(Value::Unknown, |node| value_of(file, node)))
    };
    match node.kind() {
        "interpreted_string_literal" => unescaped(text.trim_matches('"'))
            .map_or(Value::Unknown, |text| Value::Literal(Literal::Text(text))),
        "raw_string_literal" => Value::Literal(Literal::Text(text.trim_matches('`').to_owned())),
        "int_literal" => match text.replace('_', "").parse() {
            // `0755` is another number in Go.
            Ok(number) if text == "0" || !text.starts_with('0') => {
                Value::Literal(Literal::Number(number))
            }
            _ => Value::Unknown,
        },
        "iota" => Value::Iota,
        "identifier" if text == "iota" => Value::Iota,
        "identifier" => Value::Name(text.to_owned()),
        "parenthesized_expression" => children(node)
            .first()
            .map_or(Value::Unknown, |node| value_of(file, *node)),
        "unary_expression" if text.starts_with('-') => Value::Binary(
            '-',
            Box::new(Value::Literal(Literal::Number(0))),
            inner("operand"),
        ),
        "binary_expression" => {
            let op = node.child_by_field_name("operator");
            match op.map(|op| file.text(op)) {
                Some("<<") => Value::Shift,
                Some(op @ ("+" | "-" | "*")) => Value::Binary(
                    op.chars().next().unwrap_or_default(),
                    inner("left"),
                    inner("right"),
                ),
                _ => Value::Unknown,
            }
        }
        "call_expression" | "type_conversion_expression" => {
            let name = node
                .child_by_field_name("function")
                .or_else(|| node.child_by_field_name("type"));
            let argument = match node.child_by_field_name("arguments") {
                Some(arguments) => children(arguments).first().copied(),
                None => node.child_by_field_name("operand"),
            };
            match name.zip(argument) {
                Some((name, argument)) => Value::Made(
                    file.text(name).to_owned(),
                    Box::new(value_of(file, argument)),
                ),
                None => Value::Unknown,
            }
        }
        _ => Value::Unknown,
    }
}

/// The table that a tag names, and the columns.
fn fields(file: File<'_>, owner: &str, node: Node<'_>) -> (Option<String>, Vec<Column>) {
    let mut table = None;
    let mut columns = Vec::new();
    let lists = children(node).into_iter();
    let all = lists.flat_map(children);
    for field in all.filter(|node| node.kind() == "field_declaration") {
        let tag = field.child_by_field_name("tag");
        let tag = tag.map_or("", |tag| file.text(tag).trim_matches(['`', '"']));
        if let Some(found) = option(tag, "bun").and_then(|tag| {
            let mut parts = tag.split(',');
            parts.find_map(|part| part.strip_prefix("table:"))
        }) {
            table = Some(found.to_owned());
        }
        let Some(ty) = field.child_by_field_name("type") else {
            continue;
        };
        let explicit = column_name(tag);
        if explicit == Some("-") {
            continue;
        }
        for name in field.children_by_field_name("name", &mut field.walk()) {
            let own = file.text(name);
            columns.push(Column {
                field: format!("{owner}.{own}"),
                name: explicit.unwrap_or(own).to_owned(),
                is_explicit: explicit.is_some(),
                place: file.place(name),
                holds: holds(file, ty),
            });
        }
    }
    (table, columns)
}

/// `db` is for sqlx, scany and pgx.
fn column_name(tag: &str) -> Option<&str> {
    let gorm = option(tag, "gorm").and_then(|tag| {
        if tag == "-" {
            return Some("-");
        }
        let mut parts = tag.split(';');
        parts.find_map(|part| {
            let (key, value) = part.trim().split_once(':')?;
            key.eq_ignore_ascii_case("column").then_some(value)
        })
    });
    let mut names = ["db", "bun", "boil", "pg"].into_iter().filter_map(|key| {
        let name = option(tag, key)?.split(',').next()?;
        (!name.is_empty() && !name.contains(':')).then_some(name)
    });
    names.next().or(gorm)
}

/// The value of one key in `db:"name" json:"other"`.
fn option<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag.trim_start();
    while let Some((name, after)) = rest.split_once(":\"") {
        let (value, after) = after.split_once('"')?;
        if name.trim() == key {
            return Some(value);
        }
        rest = after;
    }
    None
}

fn holds(file: File<'_>, ty: Node<'_>) -> Holds {
    let text = file.text(ty);
    match ty.kind() {
        "pointer_type" => children(ty)
            .first()
            .map_or(Holds::Unclear(UNKNOWN), |inner| holds(file, *inner)),
        "slice_type" if text.ends_with("]byte") => Holds::Plain,
        "slice_type" | "array_type" => Holds::Unclear(LIST),
        "generic_type" => {
            // `sql.Null[Status]`
            let name = ty.child_by_field_name("type").map(|ty| file.text(ty));
            let name = name.and_then(|name| name.rsplit('.').next());
            let wraps = ["Null", "Value", "Option", "Optional", "Nullable"];
            let arguments = ty.child_by_field_name("type_arguments").map(children);
            match arguments.as_deref() {
                Some([only]) if name.is_some_and(|name| wraps.contains(&name)) => {
                    let inner = children(*only);
                    holds(
                        file,
                        if only.kind() == "type_elem" {
                            inner[0]
                        } else {
                            *only
                        },
                    )
                }
                _ => Holds::Unclear(UNKNOWN),
            }
        }
        "qualified_type" => match text.rsplit_once('.') {
            Some((_, "NullBool" | "Bool")) => Holds::Bool,
            Some(("sql" | "pgtype" | "null" | "zero", name)) if PLAIN.contains(&name) => {
                Holds::Plain
            }
            Some((_, name)) => Holds::Named {
                name: name.to_owned(),
                is_own: false,
            },
            None => Holds::Unclear(UNKNOWN),
        },
        "type_identifier" if text == "bool" => Holds::Bool,
        "type_identifier" if TEXTS.contains(&text) || NUMBERS.contains(&text) => Holds::Plain,
        "type_identifier" => Holds::Named {
            name: text.to_owned(),
            is_own: true,
        },
        _ => Holds::Unclear(UNKNOWN),
    }
}
