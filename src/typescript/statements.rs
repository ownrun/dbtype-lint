//! Read the statements of a file: types, enums, interfaces, classes, functions and constants.

use std::collections::BTreeMap;
use std::sync::Arc;

use tree_sitter::Node;

use crate::code::{File, Language, Literal, Source, children};
use crate::rust::{Column, Holds};
use crate::stored::Native;
use crate::typescript::body::Returns;
use crate::typescript::drizzle::drizzle_table;
use crate::typescript::shape::{Shape, shape_of};
use crate::typescript::value::{Value, key, string, value_of};
use crate::typescript::{Constant, FilePath, LISTS, Row, TypeScript, class_validator, part};

impl<'a> TypeScript<'a> {
    pub fn read(&mut self, path: &'a FilePath, text: &'a str) {
        let file = File { path, text };
        if let Some(tree) = file.parse(&file.typescript()) {
            self.read_statements(file, tree.root_node());
        }
    }

    fn read_statements(&mut self, file: File<'a>, parent: Node<'_>) {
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
            if node.has_error() && !errors_are_in_fields(node) {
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
                        self.read_row(file, (name, body), None, false);
                    }
                }
                "class_declaration" | "abstract_class_declaration" => {
                    let (name, body) = (part(node, "name"), part(node, "body"));
                    let all = [decorators, self::decorators(node)].concat();
                    let table = all.iter().find_map(|node| entity(file, *node));
                    let mut all = all.iter();
                    let is_entity = all.any(|node| file.text(*node).starts_with("@Entity("));
                    if let Some((name, body)) = name.zip(body) {
                        self.read_methods(file, node, (name, body));
                        self.read_row(file, (name, body), table, is_entity);
                    }
                }
                "function_declaration" => {
                    if let Some(name) = part(node, "name") {
                        self.add_function(file, file.text(name).to_owned(), node, node);
                    }
                }
                "lexical_declaration" => {
                    let all = children(node).into_iter();
                    all.filter(|node| node.kind() == "variable_declarator")
                        .for_each(|one| self.read_constant(file, one, node));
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
            return self.read_row(file, (name, value), None, false);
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

    fn read_row(
        &mut self,
        file: File<'_>,
        (name, body): (Node<'_>, Node<'_>),
        table: Option<String>,
        // Others can be the body of a request.
        is_entity: bool,
    ) {
        let owner = file.text(name).to_owned();
        let (mut columns, mut checks) = (Vec::new(), BTreeMap::new());
        for field in children(body) {
            let is_field =
                ["property_signature", "public_field_definition"].contains(&field.kind());
            let (Some(name), true) = (part(field, "name"), is_field) else {
                continue;
            };
            let own = key(file, name);
            let ty = part(field, "type").and_then(|ty| children(ty).first().copied());
            let shape = ty
                .filter(|_| !field.has_error())
                .map_or(Shape::Unknown, |ty| shape_of(file, ty));
            if let ("Database" | "DB", Shape::Name(ty)) = (owner.as_str(), &shape) {
                self.tables.insert(ty.clone(), own.clone());
            }
            let explicit = decorators(field)
                .iter()
                .find_map(|node| option_of(file, *node, "name"));
            let own_decorators = decorators(field);
            if is_entity {
                checks.insert(
                    columns.len(),
                    class_validator::checks(file, &own_decorators),
                );
            }
            let decorators = own_decorators.iter().map(|node| file.text(*node));
            let decorators: String = decorators.flat_map(str::split_whitespace).collect();
            let is_optional = children_text(file, field, name).starts_with('?');
            let column = Column {
                field: format!("{owner}.{own}"),
                is_explicit: explicit.is_some(),
                name: explicit.unwrap_or(own),
                place: file.place(name),
                holds: Holds::Plain,
                native: Native {
                    takes_null: (is_optional || decorators.contains("nullable:true"))
                        .then_some(true),
                    basic: None,
                    // `@Column(() => Name)` has several columns.
                    is_column: decorators.contains("@Column(") && !decorators.contains("=>"),
                },
            };
            columns.push((column, shape));
        }
        self.rows.push(Row {
            place: file.place(name),
            name: owner,
            table,
            columns,
            checks,
        });
    }

    /// `whole` is what the parser can read again.
    fn add_function(&mut self, file: File<'a>, name: String, node: Node<'_>, whole: Node<'_>) {
        let range = whole.range();
        let function = (Source { file, range }, Returns::new(file, node));
        let found = self.functions.entry(name).or_default();
        found.push((Arc::clone(file.path), function));
    }

    fn read_methods(&mut self, file: File<'a>, node: Node<'_>, (name, body): (Node<'_>, Node<'_>)) {
        let owner = file.text(name);
        let range = node.range();
        self.classes
            .insert(owner.to_owned(), Source { file, range });
        for method in children(body) {
            let is_static = file.text(method).split_whitespace().take(3);
            let is_static = is_static.collect::<Vec<_>>().contains(&"static");
            if let Some(name) = part(method, "name").filter(|_| is_static)
                && method.kind() == "method_definition"
            {
                let name = format!("{owner}.{}", file.text(name));
                self.add_function(file, name, method, node);
            }
        }
    }

    fn read_constant(&mut self, file: File<'a>, node: Node<'_>, whole: Node<'_>) {
        let (Some(name), Some(value)) = (part(node, "name"), part(node, "value")) else {
            return;
        };
        if name.kind() != "identifier" {
            return;
        }
        if let Some(row) = drizzle_table(file, name, value) {
            return self.rows.push(row);
        }
        let own = file.text(name).to_owned();
        if ["arrow_function", "function_expression"].contains(&value.kind()) {
            return self.add_function(file, own, value, whole);
        }
        let range = whole.range();
        let source = (Arc::clone(file.path), Source { file, range });
        self.sources.entry(own.clone()).or_default().push(source);
        let mut is_fixed = false;
        let mut inner = value;
        loop {
            let next = match inner.kind() {
                "as_expression" | "satisfies_expression" => inner.named_child(0),
                "call_expression" if file.text(inner).starts_with("Object.freeze(") => {
                    let list = part(inner, "arguments").map(children).unwrap_or_default();
                    list.first().copied()
                }
                _ => None,
            };
            is_fixed |= file.text(inner).trim_end().ends_with("as const");
            match next {
                Some(next) => inner = next,
                None => break,
            }
        }
        let value = value_of(file, value);
        // The lists of zod and Drizzle keep their texts without `as const`.
        is_fixed |= matches!(&value, Value::Member(_, name) if LISTS.contains(&name.as_str()));
        let constant = Constant {
            value,
            is_fixed,
            is_exact: file.text(whole).starts_with("const") && part(node, "type").is_none(),
        };
        let found = self.constants.entry(own).or_default();
        found.push((Arc::clone(file.path), constant));
    }
}

const FIELDS: &[&str] = &[
    "property_signature",
    "public_field_definition",
    "method_signature",
    "method_definition",
];

/// Whether the rest of the type can be read.
fn errors_are_in_fields(node: Node<'_>) -> bool {
    let all = |node: Node<'_>| children(node).into_iter().all(errors_are_in_fields);
    FIELDS.contains(&node.kind()) || (!node.is_error() && !node.is_missing() && all(node))
}

fn decorators(node: Node<'_>) -> Vec<Node<'_>> {
    let mut found = children(node);
    found.retain(|node| node.kind() == "decorator");
    found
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

/// What comes after a part of a node.
fn children_text<'t>(file: File<'t>, node: Node<'_>, after: Node<'_>) -> &'t str {
    let start = after.end_byte() - node.start_byte();
    file.text(node)
        .get(start..)
        .unwrap_or_default()
        .trim_start()
}
