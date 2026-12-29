//! Read Go types: named types with their constants and checks, and the fields of structs.

mod body;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, Literal, Source, children, unescaped, values_of, whole_number};
use crate::go::body::{Body, Returns};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::stored::{Basic, Native};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks;
use crate::values::rule::Rule;

/// The value of a constant, before the other files are read.
#[derive(Debug, Clone)]
pub enum Value {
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

/// What stands behind the name of a type.
#[derive(Debug, Clone)]
enum Base {
    All(Values),
    /// Such as `[32]byte`, where the type is the rule.
    Exactly(Values),
    Name(String),
    Other,
}

#[derive(Debug, Clone)]
struct Struct {
    name: String,
    place: Place,
    table: Option<String>,
    columns: Vec<Column>,
    /// The fields with a rule in a tag, as types of their own.
    ruled: Vec<(Column, Result<Reading, Unreadable>)>,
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

/// A folder is a package.
#[derive(Debug, Default)]
pub struct Go<'a> {
    packages: BTreeMap<PathBuf, Package<'a>>,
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

impl<'a> Go<'a> {
    pub fn read(&mut self, path: &'a Arc<Path>, text: &'a str) {
        let file = File { path, text };
        let Some(tree) = file.parse(&tree_sitter_go::LANGUAGE.into()) else {
            return;
        };
        let imports = imports(file, tree.root_node());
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
                    .for_each(|spec| package.read_type(file, &imports, spec)),
                "const_declaration" => package.read_constants(file, node),
                "var_declaration" => package.read_variables(file, node),
                "method_declaration" | "function_declaration" => package.read_function(file, node),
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

    fn read_constants(&mut self, file: File<'a>, node: Node<'_>) {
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
            let definition = match self.wrapper(row) {
                Some(definition) if table.is_none() => definition,
                _ => Definition::Row {
                    table,
                    columns: row.columns.clone(),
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

    fn values(&self, ty: &str, base: &Values) -> Definition {
        let checked = self.checked(ty, None, base);
        if let Some(Ok(reading)) = &checked
            && reading.unread.is_none()
        {
            return Definition::Given(Ok(reading.clone()));
        }
        let own = |constant: &&Constant| constant.name != "_" && self.type_of(constant) == Some(ty);
        let constants: Vec<_> = self.constants.iter().filter(own).collect();
        let is_flag = |constant: &&Constant| matches!(constant.value, Value::Shift);
        if constants.is_empty() || constants.iter().any(is_flag) {
            return checked.map_or_else(|| Definition::Free(base.clone()), Definition::Given);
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
            let name = &constant.name;
            let is_end = |end: &str| {
                let before = name.len().checked_sub(end.len());
                let (before, last) = before
                    .and_then(|at| name.split_at_checked(at))
                    .unwrap_or(("", ""));
                // `Weekend` has no such word.
                last.eq_ignore_ascii_case(end)
                    && (before.is_empty()
                        || before.ends_with('_')
                        || last.starts_with(char::is_uppercase))
            };
            let start = name.get(..3).unwrap_or_default().to_lowercase();
            let is_count = ["count", "max", "end", "limit", "sentinel"]
                .into_iter()
                .any(is_end)
                || ["num", "max"].contains(&start.as_str());
            if is_count && matches!(value, Literal::Number(_)) {
                return refuse("cannot tell if this constant is a value or a limit");
            }
            all.insert(value);
        }
        match values_of(&all) {
            Some(values) => Definition::Constants(values),
            None => Definition::Free(base.clone()),
        }
    }

    fn type_of<'b>(&'b self, constant: &'b Constant) -> Option<&'b str> {
        match (&constant.ty, &constant.value) {
            (Some(ty), _) | (None, Value::Made(ty, _)) => Some(ty),
            _ => None,
        }
    }

    /// The value of an expression in a function.
    pub fn constant(&self, file: File<'_>, node: Node<'_>) -> Option<Literal> {
        self.literal(&value_of(file, node), 0, 0)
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

pub fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node);
    let inner = |name: &str| {
        let node = node.child_by_field_name(name);
        Box::new(node.map_or(Value::Unknown, |node| value_of(file, node)))
    };
    match node.kind() {
        "interpreted_string_literal" => unescaped(text.trim_matches('"'))
            .map_or(Value::Unknown, |text| Value::Literal(Literal::Text(text))),
        "raw_string_literal" => Value::Literal(Literal::Text(text.trim_matches('`').to_owned())),
        "int_literal" => {
            let number = whole_number(text).map(Literal::Number);
            number.map_or(Value::Unknown, Value::Literal)
        }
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

/// The paths of the packages, with the names that the file gives them.
type Imports = Vec<(Option<String>, String)>;

fn imports(file: File<'_>, root: Node<'_>) -> Imports {
    let declarations = children(root).into_iter();
    let declarations = declarations.filter(|node| node.kind() == "import_declaration");
    let specs = declarations
        .flat_map(children)
        .flat_map(|node| match node.kind() {
            "import_spec_list" => children(node),
            _ => vec![node],
        });
    specs
        .filter_map(|spec| {
            let name = spec.child_by_field_name("name");
            let path = file.text(spec.child_by_field_name("path")?);
            Some((
                name.map(|name| file.text(name).to_owned()),
                path.trim_matches(['"', '`']).to_owned(),
            ))
        })
        .collect()
}

/// The folder of a package, which can have another name in this file.
fn folder_of<'b>(imports: &'b Imports, package: &'b str) -> &'b str {
    let named = |(name, _): &&(Option<String>, String)| name.as_deref() == Some(package);
    let path = imports.iter().find(named);
    path.and_then(|(_, path)| path.rsplit('/').next())
        .unwrap_or(package)
}

/// The table that a tag names, and the columns.
fn fields(
    file: File<'_>,
    imports: &Imports,
    (owner, place): (String, Place),
    node: Node<'_>,
) -> Struct {
    let mut table = None;
    let (mut columns, mut ruled) = (Vec::new(), Vec::new());
    let lists = children(node).into_iter();
    let all = lists.flat_map(children);
    for field in all.filter(|node| node.kind() == "field_declaration") {
        let tag = field.child_by_field_name("tag").map(|tag| file.text(tag));
        // Go allows both `...` and "...".
        let tag = tag.map_or_else(String::new, |tag| match tag.strip_prefix('"') {
            Some(text) => unescaped(text.strip_suffix('"').unwrap_or(text)).unwrap_or_default(),
            None => tag.trim_matches('`').to_owned(),
        });
        let tag = tag.as_str();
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
            let mut column = Column {
                field: format!("{owner}.{own}"),
                name: explicit.unwrap_or(own).to_owned(),
                is_explicit: explicit.is_some(),
                place: file.place(name),
                holds: holds(file, imports, ty),
                native: Native::default(),
            };
            column.native = native(tag, file.text(ty), &column);
            // Without the name of a column, the struct can be the body of a request.
            if let (Holds::Basic(base), true, true) = (
                &column.holds,
                column.is_explicit,
                ty.kind() != "pointer_type",
            ) {
                let rules = ["validate", "binding"].map(|key| option(tag, key));
                let rules: Vec<_> = rules.into_iter().flatten().collect();
                if let Some(reading) = body::tag(&rules, base, &column.place) {
                    column.holds = Holds::Named {
                        name: column.field.clone(),
                        package: None,
                    };
                    ruled.push((column.clone(), reading));
                }
            }
            columns.push(column);
        }
    }
    Struct {
        name: owner,
        place,
        table,
        columns,
        ruled,
    }
}

/// GORM, Bun and go-pg read NULL as an empty value. Those with the tag `db` fail.
fn native(tag: &str, ty: &str, column: &Column) -> Native {
    let inner = ty.trim_start_matches('*');
    let basic = match &column.holds {
        Holds::Basic(values) => Some(Basic::of(values)),
        Holds::Bool if inner == "bool" => Some(Basic::Bool),
        _ => None,
    };
    let is_filled = inner == "time.Time" || basic.is_some() && !inner.starts_with('[');
    Native {
        takes_null: match (inner.len() < ty.len(), is_filled) {
            (true, _) => Some(true),
            (_, true) if option(tag, "db").is_some() => Some(false),
            _ => None,
        },
        basic,
        is_column: column.is_explicit,
    }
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

fn holds(file: File<'_>, imports: &Imports, ty: Node<'_>) -> Holds {
    let text = file.text(ty);
    match ty.kind() {
        "pointer_type" => children(ty)
            .first()
            .map_or(Holds::Unclear(UNKNOWN), |inner| {
                holds(file, imports, *inner)
            }),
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
                    let inner = inner.first().filter(|_| only.kind() == "type_elem");
                    holds(file, imports, *inner.unwrap_or(only))
                }
                _ => Holds::Unclear(UNKNOWN),
            }
        }
        "qualified_type" => match text.rsplit_once('.') {
            Some((_, "NullBool" | "Bool")) => Holds::Bool,
            Some(("sql" | "pgtype" | "null" | "zero", name)) if PLAIN.contains(&name) => {
                Holds::Plain
            }
            Some((package, name)) => Holds::Named {
                name: name.to_owned(),
                package: Some(folder_of(imports, package).to_owned()),
            },
            None => Holds::Unclear(UNKNOWN),
        },
        "type_identifier" if text == "bool" => Holds::Bool,
        "type_identifier" => basic(text).map_or_else(
            || Holds::Named {
                name: text.to_owned(),
                package: None,
            },
            Holds::Basic,
        ),
        _ => Holds::Unclear(UNKNOWN),
    }
}
