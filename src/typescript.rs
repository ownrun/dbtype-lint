//! Read TypeScript types: unions, enums, lists of constants, zod and Drizzle, and the fields of
//! interfaces, classes and Drizzle tables.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use tree_sitter::Node;

use crate::code::{File, Language, Literal, children, unescaped, values_of};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, RustType};

type FilePath = Arc<Path>;
type Members = Vec<(String, Value)>;

/// A type, before the other files are read.
#[derive(Debug, Clone)]
enum Shape {
    Literal(Literal),
    Union(Vec<Shape>),
    Name(String),
    /// `typeof X`
    TypeOf(String),
    /// `X[number]`
    Elements(Box<Shape>),
    /// `keyof X`
    Keys(Box<Shape>),
    /// `X[keyof X]`
    Members(Box<Shape>),
    /// `z.infer<typeof X>`
    Inferred(String),
    /// `null`
    Nothing,
    Plain,
    Bool,
    Unknown,
}

/// A value, before the other files are read.
#[derive(Debug, Clone)]
enum Value {
    Literal(Literal),
    List(Vec<Value>),
    Object(Members),
    Name(String),
    /// `Status.New`
    Member(String, String),
    /// `...X`
    Spread(Box<Value>),
    /// `z.enum(X)` and others that list the values of X.
    Schema(Box<Value>),
    Unknown,
}

#[derive(Debug, Clone)]
struct Constant {
    value: Value,
    /// `as const`
    is_fixed: bool,
}

/// What a type comes down to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    Values(BTreeSet<Literal>),
    Nothing,
    Plain,
    Bool,
    Unknown,
}

#[derive(Debug, Default)]
pub struct TypeScript {
    /// By name. Two files can use one name.
    types: BTreeMap<String, Vec<(FilePath, Shape)>>,
    constants: BTreeMap<String, Vec<(FilePath, Constant)>>,
    /// The members with their values.
    enums: BTreeMap<String, Vec<(FilePath, Members)>>,
    places: Vec<(String, Place)>,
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
}

const UNKNOWN: &str = "the linter does not know the type of this field";

impl TypeScript {
    pub fn read(&mut self, path: &FilePath, text: &str) {
        let file = File { path, text };
        let is_tsx = path.extension().is_some_and(|extension| extension == "tsx");
        let grammar = if is_tsx {
            tree_sitter_typescript::LANGUAGE_TSX
        } else {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT
        };
        if let Some(tree) = file.parse(&grammar.into()) {
            self.read_statements(file, tree.root_node());
        }
    }

    fn read_statements(&mut self, file: File<'_>, parent: Node<'_>) {
        for node in children(parent) {
            let decorators = decorators(node);
            let mut node = node;
            while ["export_statement", "ambient_declaration"].contains(&node.kind()) {
                let inner = node.child_by_field_name("declaration");
                match inner.or_else(|| children(node).last().copied()) {
                    Some(inner) => node = inner,
                    None => break,
                }
            }
            let is_type = matches!(
                node.kind(),
                "type_alias_declaration" | "enum_declaration" | "interface_declaration"
            );
            if node.has_error() {
                if is_type {
                    self.findings.push(file.unread(node, Language::TypeScript));
                }
                continue;
            }
            match node.kind() {
                "type_alias_declaration" => self.read_alias(file, node),
                "enum_declaration" => self.read_enum(file, node),
                "interface_declaration" => {
                    let (name, body) = (part(node, "name"), part(node, "body"));
                    if let Some((name, body)) = name.zip(body) {
                        self.read_row(file, name, body, None);
                    }
                }
                "class_declaration" | "abstract_class_declaration" => {
                    let (name, body) = (part(node, "name"), part(node, "body"));
                    let all = [decorators, self::decorators(node)].concat();
                    let table = all.iter().find_map(|node| entity(file, *node));
                    if let Some((name, body)) = name.zip(body) {
                        self.read_row(file, name, body, table);
                    }
                }
                "lexical_declaration" => {
                    let all = children(node).into_iter();
                    all.filter(|node| node.kind() == "variable_declarator")
                        .for_each(|node| self.read_constant(file, node));
                }
                "internal_module" | "module" => {
                    if let Some(body) = part(node, "body") {
                        self.read_statements(file, body);
                    }
                }
                _ => {}
            }
        }
    }

    fn read_alias(&mut self, file: File<'_>, node: Node<'_>) {
        let (Some(name), Some(value)) = (part(node, "name"), part(node, "value")) else {
            return;
        };
        if value.kind() == "object_type" {
            return self.read_row(file, name, value, None);
        }
        // A type with parameters has no values of its own.
        let shape = match part(node, "type_parameters") {
            Some(_) => Shape::Unknown,
            None => shape_of(file, value),
        };
        self.add_type(file, name, shape);
    }

    fn add_type(&mut self, file: File<'_>, name: Node<'_>, shape: Shape) {
        let text = file.text(name).to_owned();
        self.places.push((text.clone(), file.place(name)));
        let found = self.types.entry(text).or_default();
        found.push((Arc::clone(file.path), shape));
    }

    fn read_enum(&mut self, file: File<'_>, node: Node<'_>) {
        let (Some(name), Some(body)) = (part(node, "name"), part(node, "body")) else {
            return;
        };
        let mut next = Some(0);
        let mut members = Vec::new();
        for member in children(body) {
            let value = match part(member, "value") {
                Some(value) => value_of(file, value),
                None => next.map_or(Value::Unknown, |next| Value::Literal(Literal::Number(next))),
            };
            next = match value {
                Value::Literal(Literal::Number(number)) => number.checked_add(1),
                _ => None,
            };
            let own = part(member, "name").unwrap_or(member);
            members.push((key(file, own), value));
        }
        let text = file.text(name).to_owned();
        self.places.push((text.clone(), file.place(name)));
        let found = self.enums.entry(text).or_default();
        found.push((Arc::clone(file.path), members));
    }

    fn read_row(&mut self, file: File<'_>, name: Node<'_>, body: Node<'_>, table: Option<String>) {
        let owner = file.text(name).to_owned();
        let mut columns = Vec::new();
        for field in children(body) {
            let is_field =
                ["property_signature", "public_field_definition"].contains(&field.kind());
            let (Some(name), true) = (part(field, "name"), is_field) else {
                continue;
            };
            let own = key(file, name);
            let ty = part(field, "type").and_then(|ty| children(ty).first().copied());
            let shape = ty.map_or(Shape::Unknown, |ty| shape_of(file, ty));
            if let ("Database" | "DB", Shape::Name(ty)) = (owner.as_str(), &shape) {
                self.tables.insert(ty.clone(), own.clone());
            }
            let explicit = decorators(field)
                .iter()
                .find_map(|node| option_of(file, *node, "name"));
            let column = Column {
                field: format!("{owner}.{own}"),
                is_explicit: explicit.is_some(),
                name: explicit.unwrap_or(own),
                place: file.place(name),
                holds: Holds::Plain,
            };
            columns.push((column, shape));
        }
        self.rows.push(Row {
            place: file.place(name),
            name: owner,
            table,
            columns,
        });
    }

    fn read_constant(&mut self, file: File<'_>, node: Node<'_>) {
        let (Some(name), Some(value)) = (part(node, "name"), part(node, "value")) else {
            return;
        };
        if name.kind() != "identifier" {
            return;
        }
        if let Some(row) = drizzle_table(file, name, value) {
            return self.rows.push(row);
        }
        let mut is_fixed = false;
        let mut inner = value;
        while ["as_expression", "satisfies_expression"].contains(&inner.kind()) {
            is_fixed |= file.text(inner).trim_end().ends_with("as const");
            let Some(first) = inner.named_child(0) else {
                break;
            };
            inner = first;
        }
        let constant = Constant {
            value: value_of(file, value),
            is_fixed,
        };
        let found = self
            .constants
            .entry(file.text(name).to_owned())
            .or_default();
        found.push((Arc::clone(file.path), constant));
    }

    /// The one in the same file, or the only one.
    ///
    /// shortcut: a name from another package that these files also use is taken for theirs. Read the
    /// `import` lines if that ever happens.
    fn one<'a, T>(
        all: &'a BTreeMap<String, Vec<(FilePath, T)>>,
        name: &str,
        path: &FilePath,
    ) -> Option<&'a (FilePath, T)> {
        let found = all.get(name)?;
        let mut near = found.iter().filter(|(own, _)| own == path);
        match (near.next(), near.next(), &found[..]) {
            (Some(only), None, _) | (None, _, [only]) => Some(only),
            _ => None,
        }
    }

    fn resolve(&self, shape: &Shape, path: &FilePath, depth: u8) -> Found {
        if depth > 20 {
            return Found::Unknown;
        }
        let next = |shape: &Shape| self.resolve(shape, path, depth + 1);
        let listed = |found: Option<BTreeSet<Literal>>| found.map_or(Found::Unknown, Found::Values);
        match shape {
            Shape::Literal(literal) => Found::Values(BTreeSet::from([literal.clone()])),
            Shape::Nothing => Found::Nothing,
            Shape::Plain => Found::Plain,
            Shape::Bool => Found::Bool,
            Shape::Unknown => Found::Unknown,
            Shape::Union(parts) => {
                let mut all = BTreeSet::new();
                let mut kinds = Vec::new();
                for part in parts {
                    match next(part) {
                        Found::Values(values) => all.extend(values),
                        Found::Nothing => {}
                        kind => kinds.push(kind),
                    }
                }
                match (&kinds[..], all.is_empty()) {
                    ([], false) => Found::Values(all),
                    ([], true) => Found::Nothing,
                    // `'new' | string` takes any text.
                    ([one], _) => one.clone(),
                    _ => Found::Unknown,
                }
            }
            Shape::Name(name) => match Self::one(&self.types, name, path) {
                Some((path, shape)) => self.resolve(shape, path, depth + 1),
                None => {
                    // `Status` or, for one member, `Status.New`
                    let (name, member) = match name.split_once('.') {
                        Some((name, member)) => (name, Some(member)),
                        None => (name.as_str(), None),
                    };
                    let Some((path, members)) = Self::one(&self.enums, name, path) else {
                        return Found::Unknown;
                    };
                    let members = members
                        .iter()
                        .filter(|(own, _)| member.is_none_or(|member| own == member))
                        .map(|(_, value)| self.literal(value, path, depth + 1));
                    listed(members.collect())
                }
            },
            Shape::TypeOf(_) => Found::Unknown,
            Shape::Elements(inner) => match &**inner {
                Shape::TypeOf(name) => listed(self.elements_of(name, path, depth)),
                _ => Found::Unknown,
            },
            Shape::Keys(inner) => match &**inner {
                Shape::TypeOf(name) => {
                    let keys = match Self::one(&self.constants, name, path) {
                        Some((_, constant)) => object(&constant.value).map(|pairs| {
                            pairs
                                .iter()
                                .map(|(key, _)| Literal::Text(key.clone()))
                                .collect()
                        }),
                        None => Self::one(&self.enums, name, path).map(|(_, members)| {
                            members
                                .iter()
                                .map(|(key, _)| Literal::Text(key.clone()))
                                .collect()
                        }),
                    };
                    listed(keys)
                }
                _ => Found::Unknown,
            },
            Shape::Members(inner) => match &**inner {
                Shape::TypeOf(name) => match Self::one(&self.constants, name, path) {
                    Some((path, constant)) if constant.is_fixed => {
                        let pairs = object(&constant.value).map(|pairs| {
                            let values = pairs.iter();
                            values
                                .map(|(_, value)| self.literal(value, path, depth + 1))
                                .collect()
                        });
                        listed(pairs.flatten())
                    }
                    _ => Found::Unknown,
                },
                _ => Found::Unknown,
            },
            Shape::Inferred(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if matches!(constant.value, Value::Schema(_)) => {
                    listed(self.list(&constant.value, path, depth + 1))
                }
                _ => Found::Unknown,
            },
        }
    }

    /// `typeof X[number]`. Without `as const`, X holds any text.
    fn elements_of(&self, name: &str, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        // `typeof statusEnum.enumValues[number]` of Drizzle.
        if let Some(name) = name
            .strip_suffix(".enumValues")
            .or(name.strip_suffix(".options"))
        {
            let (path, constant) = Self::one(&self.constants, name, path)?;
            let is_schema = matches!(constant.value, Value::Schema(_));
            return self
                .list(&constant.value, path, depth + 1)
                .filter(|_| is_schema);
        }
        let (path, constant) = Self::one(&self.constants, name, path)?;
        let list = self.list(&constant.value, path, depth + 1);
        list.filter(|_| constant.is_fixed)
    }

    fn literal(&self, value: &Value, path: &FilePath, depth: u8) -> Option<Literal> {
        if depth > 20 {
            return None;
        }
        match value {
            Value::Literal(literal) => Some(literal.clone()),
            Value::Name(name) => {
                let (path, constant) = Self::one(&self.constants, name, path)?;
                self.literal(&constant.value, path, depth + 1)
            }
            Value::Member(name, member) => {
                let find = |pairs: &[(String, Value)], path: &FilePath| {
                    let (_, value) = pairs.iter().find(|(key, _)| key == member)?;
                    self.literal(value, path, depth + 1)
                };
                match Self::one(&self.enums, name, path) {
                    Some((path, members)) => find(members, path),
                    None => {
                        let (path, constant) = Self::one(&self.constants, name, path)?;
                        find(object(&constant.value)?, path)
                    }
                }
            }
            _ => None,
        }
    }

    /// The values of a list, of an object or of an enum.
    fn list(&self, value: &Value, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
        if depth > 20 {
            return None;
        }
        match value {
            Value::List(items) => {
                let mut all = BTreeSet::new();
                for item in items {
                    match item {
                        Value::Spread(inner) => all.extend(self.list(inner, path, depth + 1)?),
                        item => {
                            all.insert(self.literal(item, path, depth + 1)?);
                        }
                    }
                }
                Some(all)
            }
            Value::Object(pairs) => {
                let values = pairs.iter();
                values
                    .map(|(_, value)| self.literal(value, path, depth + 1))
                    .collect()
            }
            Value::Schema(inner) => self.list(inner, path, depth + 1),
            Value::Name(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) => self.list(&constant.value, path, depth + 1),
                None => {
                    let (path, members) = Self::one(&self.enums, name, path)?;
                    let values = members.iter();
                    values
                        .map(|(_, value)| self.literal(value, path, depth + 1))
                        .collect()
                }
            },
            // `statusEnum.enumValues`
            Value::Member(name, member) if member == "enumValues" || member == "options" => {
                self.list(&Value::Name(name.clone()), path, depth + 1)
            }
            _ => None,
        }
    }

    /// The types of all files.
    pub fn finish(mut self) -> (Vec<RustType>, Vec<Finding>) {
        let mut found = Vec::new();
        for (name, place) in &self.places {
            let definition = match self.resolve(&Shape::Name(name.clone()), &place.path, 0) {
                Found::Plain => Definition::Free,
                Found::Values(values) => given(&values, place),
                Found::Nothing | Found::Bool | Found::Unknown => unread(place),
            };
            found.push(RustType::new(name.clone(), place.clone(), definition));
        }
        for row in std::mem::take(&mut self.rows) {
            let mut columns = Vec::new();
            for (mut column, shape) in row.columns {
                column.holds = self.holds(&shape, &column, &mut found);
                columns.push(column);
            }
            let definition = Definition::Row {
                table: row.table.or_else(|| self.tables.get(&row.name).cloned()),
                columns,
            };
            found.push(RustType::new(row.name, row.place, definition));
        }
        (found, self.findings)
    }

    /// A type that is written in the field gets the name `Order["status"]`.
    fn holds(&self, shape: &Shape, column: &Column, types: &mut Vec<RustType>) -> Holds {
        let path = &column.place.path;
        let mut named = shape;
        if let Shape::Union(parts) = shape {
            let mut others = parts.iter().filter(|part| !matches!(part, Shape::Nothing));
            if let (Some(only), None) = (others.next(), others.next()) {
                named = only;
            }
        }
        match self.resolve(shape, path, 0) {
            Found::Plain => Holds::Plain,
            Found::Bool => Holds::Bool,
            Found::Values(values) => {
                if let Shape::Name(name) = named
                    && !name.contains('.')
                {
                    return Holds::Named {
                        name: name.clone(),
                        is_own: true,
                    };
                }
                let name = match column.field.split_once('.') {
                    Some((owner, field)) => format!("{owner}[\"{field}\"]"),
                    None => column.field.clone(),
                };
                let definition = given(&values, &column.place);
                types.push(RustType::new(
                    name.clone(),
                    column.place.clone(),
                    definition,
                ));
                Holds::Named { name, is_own: true }
            }
            Found::Nothing | Found::Unknown => Holds::Unclear(UNKNOWN),
        }
    }
}

fn given(values: &BTreeSet<Literal>, place: &Place) -> Definition {
    values_of(values).map_or_else(|| unread(place), |values| Definition::Given(Ok(values)))
}

fn unread(place: &Place) -> Definition {
    Definition::Given(Err(Unreadable {
        what: "the linter does not know the values of this type".to_owned(),
        place: place.clone(),
    }))
}

fn object(value: &Value) -> Option<&[(String, Value)]> {
    match value {
        Value::Object(pairs) => Some(pairs),
        _ => None,
    }
}

fn part<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.child_by_field_name(name)
}

fn decorators(node: Node<'_>) -> Vec<Node<'_>> {
    let mut found = children(node);
    found.retain(|node| node.kind() == "decorator");
    found
}

/// A key of an object, or the name of a field.
fn key(file: File<'_>, node: Node<'_>) -> String {
    file.text(node).trim_matches(['"', '\'']).to_owned()
}

fn string(file: File<'_>, node: Node<'_>) -> Option<String> {
    match value_of(file, node) {
        Value::Literal(Literal::Text(text)) => Some(text),
        _ => None,
    }
}

/// The arguments of the call in a decorator.
fn arguments<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let call = children(node).first().copied();
    let list = call.and_then(|call| part(call, "arguments"));
    list.map(children).unwrap_or_default()
}

/// The table in `@Entity('orders')` or `@Entity({ name: 'orders' })` of TypeORM.
fn entity(file: File<'_>, node: Node<'_>) -> Option<String> {
    if !file.text(node).starts_with("@Entity(") {
        return None;
    }
    let first = arguments(node).first().copied();
    first
        .and_then(|first| string(file, first))
        .or_else(|| option_of(file, node, "name"))
        .or_else(|| option_of(file, node, "tableName"))
}

/// `name` in `@Column({ name: 'status' })`.
fn option_of(file: File<'_>, node: Node<'_>, name: &str) -> Option<String> {
    let all = arguments(node).into_iter();
    all.filter(|node| node.kind() == "object")
        .flat_map(children)
        .filter(|pair| pair.kind() == "pair")
        .find(|pair| part(*pair, "key").is_some_and(|own| key(file, own) == name))
        .and_then(|pair| string(file, part(pair, "value")?))
}

fn shape_of(file: File<'_>, node: Node<'_>) -> Shape {
    let text = file.text(node);
    let inner = children(node);
    let first = || {
        let first = inner.first();
        first.map_or(Shape::Unknown, |node| shape_of(file, *node))
    };
    match node.kind() {
        "parenthesized_type" | "readonly_type" => first(),
        "union_type" => {
            let mut parts = Vec::new();
            for node in inner {
                match shape_of(file, node) {
                    Shape::Union(more) => parts.extend(more),
                    one => parts.push(one),
                }
            }
            Shape::Union(parts)
        }
        "literal_type" => match text {
            "null" | "undefined" => Shape::Nothing,
            "true" | "false" => Shape::Bool,
            _ => match inner.first().map(|node| value_of(file, *node)) {
                Some(Value::Literal(literal)) => Shape::Literal(literal),
                _ => Shape::Unknown,
            },
        },
        "predefined_type" => match text {
            "string" | "number" => Shape::Plain,
            "boolean" => Shape::Bool,
            _ => Shape::Unknown,
        },
        "type_identifier" => match text {
            "bigint" | "Buffer" | "Uint8Array" => Shape::Plain,
            _ => Shape::Name(text.to_owned()),
        },
        "nested_type_identifier" => Shape::Name(text.to_owned()),
        "type_query" => {
            let name = text.strip_prefix("typeof").unwrap_or(text).trim();
            Shape::TypeOf(name.to_owned())
        }
        "index_type_query" => Shape::Keys(Box::new(first())),
        "lookup_type" => match &inner[..] {
            [of, index] => {
                let of = shape_of(file, *of);
                let index_text = file.text(*index);
                match (&of, shape_of(file, *index)) {
                    _ if index_text == "number" => Shape::Elements(Box::new(of)),
                    (Shape::TypeOf(one), Shape::Keys(keys)) => match &*keys {
                        Shape::TypeOf(other) if one == other => Shape::Members(Box::new(of)),
                        _ => Shape::Unknown,
                    },
                    _ => Shape::Unknown,
                }
            }
            _ => Shape::Unknown,
        },
        "generic_type" => {
            let name = part(node, "name").map_or("", |name| file.text(name));
            let arguments = part(node, "type_arguments").map(children);
            let arguments = arguments.unwrap_or_default();
            let shape = |at: usize| {
                let node = arguments.get(at);
                node.map_or(Shape::Unknown, |node| shape_of(file, *node))
            };
            match name {
                // Kysely: the type of what is read, added and changed.
                "Generated" | "ColumnType" | "GeneratedAlways" | "Readonly" | "NonNullable" => {
                    shape(0)
                }
                "z.infer" | "z.output" | "z.TypeOf" | "v.InferOutput" => match shape(0) {
                    Shape::TypeOf(name) => Shape::Inferred(name),
                    _ => Shape::Unknown,
                },
                _ => Shape::Unknown,
            }
        }
        _ => Shape::Unknown,
    }
}

fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node);
    let first = || {
        let first = children(node).first().copied();
        first.map_or(Value::Unknown, |node| value_of(file, node))
    };
    let known = |literal: Option<Literal>| literal.map_or(Value::Unknown, Value::Literal);
    match node.kind() {
        "string" => {
            let inner = text.get(1..text.len() - 1).unwrap_or_default();
            known(unescaped(inner).map(Literal::Text))
        }
        "template_string" if children(node).iter().all(|n| n.kind() == "string_fragment") => {
            known(unescaped(text.trim_matches('`')).map(Literal::Text))
        }
        "number" => known(text.replace('_', "").parse().ok().map(Literal::Number)),
        "unary_expression" => {
            let number = text.replace([' ', '_'], "").parse().ok();
            known(number.map(Literal::Number))
        }
        "identifier" => Value::Name(text.to_owned()),
        "parenthesized_expression" | "as_expression" | "satisfies_expression" => first(),
        "array" => {
            let items = children(node).into_iter();
            Value::List(items.map(|item| value_of(file, item)).collect())
        }
        "spread_element" => Value::Spread(Box::new(first())),
        "object" => {
            let pairs = children(node).into_iter().map(|pair| {
                let (own, value) = (part(pair, "key")?, part(pair, "value")?);
                let is_plain = own.kind() != "computed_property_name";
                is_plain.then(|| (key(file, own), value_of(file, value)))
            });
            pairs
                .collect::<Option<Vec<_>>>()
                .map_or(Value::Unknown, Value::Object)
        }
        "member_expression" => match text.split('.').collect::<Vec<_>>()[..] {
            [name, member] => Value::Member(name.to_owned(), member.to_owned()),
            _ => Value::Unknown,
        },
        "call_expression" => called(file, node),
        _ => Value::Unknown,
    }
}

/// Calls that keep or list values.
fn called(file: File<'_>, node: Node<'_>) -> Value {
    let Some(function) = part(node, "function") else {
        return Value::Unknown;
    };
    let arguments = part(node, "arguments").map(children).unwrap_or_default();
    let argument = |at: usize| {
        let node = arguments.get(at);
        node.map_or(Value::Unknown, |node| value_of(file, *node))
    };
    let name = file.text(function);
    let last = name.rsplit('.').next().unwrap_or_default();
    match name {
        "z.enum" | "zod.enum" | "z.nativeEnum" | "v.picklist" | "v.enum" => {
            return Value::Schema(Box::new(argument(0)));
        }
        "z.literal" => return Value::Schema(Box::new(Value::List(vec![argument(0)]))),
        "pgEnum" => return Value::Schema(Box::new(argument(1))),
        "Object.freeze" => return argument(0),
        _ if last == "enum" && name.contains("Schema(") => {
            return Value::Schema(Box::new(argument(1)));
        }
        _ => {}
    }
    // `z.enum([...]).default('new')`
    let keeps = [
        "optional", "nullable", "nullish", "default", "describe", "catch",
    ];
    match part(function, "object") {
        Some(object) if keeps.contains(&last) && object.kind() == "call_expression" => {
            called(file, object)
        }
        _ => Value::Unknown,
    }
}

/// `pgTable('orders', { status: text('status', { enum: ['new'] }) })`
fn drizzle_table(file: File<'_>, name: Node<'_>, value: Node<'_>) -> Option<Row> {
    let function = part(value, "function")?;
    if !["pgTable", "mysqlTable", "sqliteTable"].contains(&file.text(function)) {
        return None;
    }
    let arguments = children(part(value, "arguments")?);
    let table = string(file, *arguments.first()?)?;
    let object = arguments.get(1).filter(|node| node.kind() == "object")?;
    let owner = file.text(name);
    let columns = children(*object).into_iter().filter_map(|pair| {
        let (own, value) = (part(pair, "key")?, part(pair, "value")?);
        let (explicit, shape) = drizzle_column(file, value);
        let name = key(file, own);
        let column = Column {
            field: format!("{owner}.{name}"),
            is_explicit: explicit.is_some(),
            name: explicit.unwrap_or(name),
            place: file.place(own),
            holds: Holds::Plain,
        };
        Some((column, shape))
    });
    Some(Row {
        name: owner.to_owned(),
        place: file.place(name),
        table: Some(table),
        columns: columns.collect(),
    })
}

/// The name of a column and its type.
fn drizzle_column(file: File<'_>, node: Node<'_>) -> (Option<String>, Shape) {
    let mut call = node;
    let mut chosen = None;
    // `text('status').$type<Status>().notNull()`
    while let Some(function) = part(call, "function") {
        let Some(object) = part(function, "object").filter(|one| one.kind() == "call_expression")
        else {
            break;
        };
        if part(function, "property").is_some_and(|one| file.text(one) == "$type") {
            let ty = part(call, "type_arguments").map(children);
            chosen = ty.and_then(|ty| Some(shape_of(file, *ty.first()?)));
        }
        call = object;
    }
    let name = part(call, "function").map_or("", |function| file.text(function));
    let arguments = part(call, "arguments").map(children).unwrap_or_default();
    let explicit = arguments.first().and_then(|first| string(file, *first));
    let options = arguments.iter().filter(|node| node.kind() == "object");
    let mut pairs = options.flat_map(|node| children(*node));
    let listed = pairs.find(|pair| part(*pair, "key").is_some_and(|own| key(file, own) == "enum"));
    let shape = if let Some(shape) = chosen {
        shape
    } else if let Some(value) = listed.and_then(|pair| part(pair, "value")) {
        listed_shape(value_of(file, value))
    } else if name == "mysqlEnum" {
        let list = arguments.iter().find(|node| node.kind() != "string");
        list.map_or(Shape::Unknown, |list| listed_shape(value_of(file, *list)))
    } else {
        match name {
            "text" | "varchar" | "char" | "integer" | "int" | "smallint" | "bigint" | "serial"
            | "bigserial" | "tinyint" | "mediumint" => Shape::Plain,
            "boolean" => Shape::Bool,
            // `statusEnum('status')`
            _ if !name.is_empty() && name.chars().all(char::is_alphanumeric) => {
                Shape::Inferred(name.to_owned())
            }
            _ => Shape::Unknown,
        }
    };
    (explicit, shape)
}

/// The type of a list that Drizzle gets.
fn listed_shape(value: Value) -> Shape {
    match value {
        Value::List(items) => {
            let items = items.into_iter().map(|item| match item {
                Value::Literal(literal) => Shape::Literal(literal),
                Value::Member(name, member) => Shape::Name(format!("{name}.{member}")),
                _ => Shape::Unknown,
            });
            Shape::Union(items.collect())
        }
        Value::Name(name) => Shape::Elements(Box::new(Shape::TypeOf(name))),
        Value::Member(name, member) => {
            Shape::Elements(Box::new(Shape::TypeOf(format!("{name}.{member}"))))
        }
        _ => Shape::Unknown,
    }
}
