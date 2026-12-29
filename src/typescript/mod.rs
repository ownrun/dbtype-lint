//! Read TypeScript types: unions, enums, lists of constants, zod and Drizzle, and the fields of
//! interfaces, classes and Drizzle tables.

pub(crate) mod body;
mod class_validator;
pub mod prisma;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, Literal, Source, children, unescaped, values_of, whole_number};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::stored::{Basic, Native};
use crate::typescript::body::{Body, Returns, find};
use crate::typescript::class_validator::Check;
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::{self, Step};
use crate::values::rule::Rule;

type FilePath = Arc<Path>;
type Members = Vec<(String, Value)>;
/// By name. Two files can use one name.
type Named<T> = BTreeMap<String, Vec<(FilePath, T)>>;

/// A type, before the other files are read.
#[derive(Debug, Clone)]
pub enum Shape {
    Literal(Literal),
    Union(Vec<Shape>),
    Name(String),
    /// `typeof X`
    TypeOf(String),
    /// `X[number]`
    Elements(Box<Shape>),
    /// `(typeof X)[number]['key']`
    Each(String, String),
    /// `${Scope}:read`, as texts and types
    Template(Vec<Shape>),
    /// `keyof X`
    Keys(Box<Shape>),
    /// `X[keyof X]`
    Members(Box<Shape>),
    /// `z.infer<typeof X>`
    Inferred(String),
    /// `Exclude<X, Y>`, or `Extract<X, Y>` if it keeps those of Y.
    Without(Box<Shape>, Box<Shape>, bool),
    /// `Order['status']`
    Field(String, String),
    /// `null`
    Nothing,
    Plain(Values),
    Bool,
    Unknown,
}

/// A value, before the other files are read.
#[derive(Debug, Clone)]
pub enum Value {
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
    /// `const X = 'new'`, without a type and not with `let`.
    is_exact: bool,
}

/// What a type comes down to.
#[derive(Debug, Clone)]
enum Found {
    Values(BTreeSet<Literal>),
    Nothing,
    Plain(Values),
    Bool,
    Unknown,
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
}

/// `z.enum([...]).options` and `pgEnum('state', [...]).enumValues`
const LISTS: &[&str] = &["options", "enumValues"];
/// A longer list is no list that somebody wrote down.
const MOST_TEXTS: usize = 1000;
const UNKNOWN: &str = "the linter does not know the type of this field";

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

    /// What a type can hold without its rule, and what the schema lets through.
    fn schema(&self, name: &str, path: &FilePath) -> Option<(Values, Result<Reading, Unreadable>)> {
        let source = self.source(name, path)?;
        let tree = source
            .file
            .parse_part(&source.file.typescript(), source.range)?;
        let node = find(source.file, tree.root_node(), name)?;
        let value = part(node, "value")?;
        let is_whole = Cell::new(false);
        let read = |base: &Values| {
            let body = Body::new(self, source.file, (name, base), &is_whole);
            let (steps, own) = body.schema(value).ok()?;
            Some((own, body.reading(&steps, node)))
        };
        let (base, _) = read(&texts())?;
        is_whole.set(false);
        read(&base)
    }

    /// What the functions let through that make or check the type.
    fn checked(
        &self,
        ty: &str,
        base: &Values,
        path: &FilePath,
    ) -> Option<Result<Reading, Unreadable>> {
        // A type of this name in another file has functions of its own.
        let is_only = self.types.get(ty).is_none_or(|all| all.len() == 1);
        let all = self.functions.iter().flat_map(|(name, all)| {
            let is_own = move |own: &&(FilePath, (Source<'a>, Returns))| is_only || own.0 == *path;
            let all = all.iter().filter(is_own);
            all.map(move |(_, (source, returns))| (name.as_str(), *source, returns))
        });
        let all: Vec<_> = all
            .filter(|(_, _, returns)| returns.ty() == Some(ty))
            .collect();
        let is_maker = |returns: &Returns| matches!(returns, Returns::Made(_));
        let has_checks = all.iter().any(|(_, _, returns)| !is_maker(returns));
        let read = |(name, source, returns): &(&str, Source<'a>, &Returns)| {
            let tree = source
                .file
                .parse_part(&source.file.typescript(), source.range)?;
            let node = find(source.file, tree.root_node(), name)?;
            let is_whole = Cell::new(false);
            let mut body = Body::new(self, source.file, (ty, base), &is_whole);
            // One that takes something else is not about the text.
            if is_maker(returns) && !body.takes_base(node) {
                return None;
            }
            let steps = body.steps(node, returns);
            Some(steps.and_then(|steps| body.reading(&steps, node)))
        };
        let makers: Vec<_> = all
            .iter()
            .filter(|one| is_maker(one.2))
            .filter_map(read)
            .collect();
        // `parseSlug` can use `isSlug`. Without a function that makes it, every check counts.
        let found: Vec<_> = match makers.is_empty() && has_checks {
            true => all.iter().filter_map(read).collect(),
            false => makers,
        };
        let found = found.into_iter().collect::<Result<Vec<_>, _>>();
        found
            .map(|all| all.into_iter().reduce(Reading::or))
            .transpose()
    }

    /// `class Slug { private constructor(readonly value: string) {} }`
    fn wrapper(&self, row: &Row) -> Option<Definition> {
        let source = self.classes.get(&row.name)?;
        if row.table.is_some() || *source.file.path != row.place.path {
            return None;
        }
        let tree = source
            .file
            .parse_part(&source.file.typescript(), source.range)?;
        let node = find(source.file, tree.root_node(), "constructor")?;
        let [input] = children(part(node, "parameters")?)[..] else {
            return None;
        };
        let ty = children(part(input, "type")?).first().copied()?;
        let Shape::Plain(base) = shape_of(source.file, ty) else {
            return None;
        };
        // `readonly value: string` in the brackets is a field too.
        let is_field = children(input)
            .iter()
            .any(|one| one.kind() == "accessibility_modifier")
            || source.file.text(input).starts_with("readonly ");
        if row.columns.len() + usize::from(is_field) != 1 {
            return None;
        }
        let modifiers = children(node);
        let mut modifiers = modifiers
            .iter()
            .filter(|one| one.kind() == "accessibility_modifier");
        let is_hidden = modifiers.any(|one| source.file.text(*one) != "public");
        let reading = if is_hidden {
            self.checked(&row.name, &base, source.file.path)?
        } else {
            let is_whole = Cell::new(false);
            let mut body = Body::new(self, source.file, (&row.name, &base), &is_whole);
            let steps = body.steps(node, &Returns::Asserts(row.name.clone()));
            steps.and_then(|steps| body.reading(&steps, node))
        };
        Some(Definition::Given(reading))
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
            Shape::Plain(values) => Found::Plain(values.clone()),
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
            Shape::TypeOf(name) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if constant.is_exact => {
                    let literal = self.literal(&constant.value, path, depth + 1);
                    listed(literal.map(|literal| BTreeSet::from([literal])))
                }
                _ => Found::Unknown,
            },
            Shape::Template(parts) => {
                let mut all = vec![String::new()];
                for part in parts {
                    let Found::Values(values) = next(part) else {
                        return Found::Unknown;
                    };
                    let longer = all.iter().flat_map(|start| {
                        values.iter().map(move |value| match value {
                            Literal::Text(text) => format!("{start}{text}"),
                            Literal::Number(number) => format!("{start}{number}"),
                        })
                    });
                    all = longer.take(MOST_TEXTS + 1).collect();
                }
                if all.len() > MOST_TEXTS {
                    return Found::Unknown;
                }
                Found::Values(all.into_iter().map(Literal::Text).collect())
            }
            Shape::Each(name, key) => match Self::one(&self.constants, name, path) {
                Some((path, constant)) if constant.is_fixed => {
                    let Value::List(items) = &constant.value else {
                        return Found::Unknown;
                    };
                    let values = items.iter().map(|item| {
                        let (_, value) = object(item)?.iter().find(|(own, _)| own == key)?;
                        self.literal(value, path, depth + 1)
                    });
                    listed(values.collect())
                }
                _ => Found::Unknown,
            },
            Shape::Field(owner, name) => {
                let rows = || self.rows.iter().filter(|row| row.name == *owner);
                let near = rows().find(|row| row.place.path == *path);
                let row = near.or_else(|| rows().next().filter(|_| rows().count() == 1));
                let field = format!("{owner}.{name}");
                let found = row.and_then(|row| {
                    let mut columns = row.columns.iter();
                    let (_, shape) = columns.find(|(column, _)| column.field == field)?;
                    Some(self.resolve(shape, &row.place.path, depth + 1))
                });
                found.unwrap_or(Found::Unknown)
            }
            Shape::Without(all, other, keeps) => match (next(all), next(other)) {
                (Found::Values(mut all), Found::Values(other)) => {
                    all.retain(|one| other.contains(one) == *keeps);
                    Found::Values(all)
                }
                _ => Found::Unknown,
            },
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
                Some((path, _)) => self
                    .schema(name, path)
                    .map_or(Found::Unknown, |(base, _)| Found::Plain(base)),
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
    pub fn list(&self, value: &Value, path: &FilePath, depth: u8) -> Option<BTreeSet<Literal>> {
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
            Value::Member(name, member) if LISTS.contains(&member.as_str()) => {
                self.list(&Value::Name(name.clone()), path, depth + 1)
            }
            _ => None,
        }
    }

    /// The types of all files.
    pub fn finish(self) -> (Vec<RustType>, Vec<Finding>) {
        let mut found = Vec::new();
        for (name, place) in &self.places {
            let definition = match self.resolve(&Shape::Name(name.clone()), &place.path, 0) {
                Found::Plain(base) => self.ruled(name, base, place),
                Found::Values(values) => given(&values, place),
                Found::Nothing | Found::Bool | Found::Unknown => self
                    .object_row(name, place, &mut found)
                    .unwrap_or_else(|| unread(place)),
            };
            found.push(RustType::new(name.clone(), place.clone(), definition));
        }
        let (mut wrappers, mut others) = (BTreeSet::new(), Vec::new());
        for row in &self.rows {
            match self.wrapper(row) {
                Some(definition) => {
                    wrappers.insert(row.name.clone());
                    found.push(RustType::new(
                        row.name.clone(),
                        row.place.clone(),
                        definition,
                    ));
                }
                None => others.push(row),
            }
        }
        for row in others {
            let mut columns = Vec::new();
            for (at, (column, shape)) in row.columns.iter().enumerate() {
                let mut column = column.clone();
                let native = &mut column.native;
                if native.takes_null.is_none() {
                    native.takes_null = self.takes_null(shape, &column.place.path, 0);
                }
                if native.basic.is_none() {
                    native.basic = match shape {
                        Shape::Plain(values) if !native.is_column => Some(Basic::of(values)),
                        Shape::Bool => Some(Basic::Bool),
                        _ => None,
                    };
                }
                let checks = row.checks.get(&at).map_or(&[][..], Vec::as_slice);
                column.holds = match self.decorated(checks, shape, &column.place) {
                    Some(reading) => own_type(&column, Definition::Given(reading), &mut found),
                    None => self.holds(shape, &column, &wrappers, &mut found),
                };
                columns.push(column);
            }
            let definition = Definition::Row {
                table: row
                    .table
                    .clone()
                    .or_else(|| self.tables.get(&row.name).cloned()),
                columns,
            };
            found.push(RustType::new(
                row.name.clone(),
                row.place.clone(),
                definition,
            ));
        }
        self.add_schemas(&mut found);
        (found, self.findings)
    }

    /// `const userSchema = z.object({ ... })` without a type, as if its type was called `user`.
    fn add_schemas(&self, found: &mut Vec<RustType>) {
        let shapes = self.types.values().flatten();
        let named: BTreeSet<_> = shapes
            .filter_map(|(_, shape)| match shape {
                Shape::Inferred(name) => Some(name),
                _ => None,
            })
            .collect();
        for (schema, all) in &self.sources {
            let end = schema.len().saturating_sub("schema".len());
            let name = match schema.get(end..) {
                Some("Schema" | "schema") if end > 0 => schema[..end].trim_end_matches('_'),
                _ => continue,
            };
            let ([(_, source)], false) = (&all[..], named.contains(schema)) else {
                continue;
            };
            // The type of the table says more about it.
            if found
                .iter()
                .any(|ty| ty.is_row() && ty.is_named_after(name))
            {
                continue;
            }
            if let Some((place, definition)) = self.object_of((schema, schema), *source, found) {
                found.push(RustType::new(name.to_owned(), place, definition));
            }
        }
    }

    /// What the decorators of a field let through, if it holds a text or a number.
    fn decorated(
        &self,
        checks: &[Check],
        shape: &Shape,
        place: &Place,
    ) -> Option<Result<Reading, Unreadable>> {
        let base = match shape {
            Shape::Plain(base) => base,
            Shape::Union(parts) => {
                let mut others = parts.iter().filter(|one| !matches!(one, Shape::Nothing));
                match (others.next(), others.next()) {
                    (Some(Shape::Plain(base)), None) => base,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let test = class_validator::test(self, checks, base)?;
        Some(checks::reading(&[Step::Must(test)], (base, base), place))
    }

    /// Whether null is one of the values. Nothing if a part of the type is not known.
    fn takes_null(&self, shape: &Shape, path: &FilePath, depth: u8) -> Option<bool> {
        match shape {
            Shape::Nothing => Some(true),
            Shape::Union(parts) => {
                let mut all = parts.iter().map(|part| self.takes_null(part, path, depth));
                if all.clone().any(|one| one == Some(true)) {
                    return Some(true);
                }
                all.all(|one| one == Some(false)).then_some(false)
            }
            Shape::Name(name) if depth < 20 => match Self::one(&self.types, name, path) {
                Some((path, shape)) => self.takes_null(shape, path, depth + 1),
                None => Self::one(&self.enums, name, path).map(|_| false),
            },
            Shape::Literal(_) | Shape::Plain(_) | Shape::Bool | Shape::Template(_) => Some(false),
            _ => None,
        }
    }

    /// `type Order = z.infer<typeof orderSchema>`, with a `z.object` in the constant.
    fn object_row(
        &self,
        name: &str,
        place: &Place,
        types: &mut Vec<RustType>,
    ) -> Option<Definition> {
        let (path, Shape::Inferred(schema)) = Self::one(&self.types, name, &place.path)? else {
            return None;
        };
        let source = self.source(schema, path)?;
        let (_, definition) = self.object_of((name, schema), source, types)?;
        Some(definition)
    }

    /// The fields of a `z.object`, as those of `name`.
    fn object_of(
        &self,
        (name, schema): (&str, &str),
        source: Source<'a>,
        types: &mut Vec<RustType>,
    ) -> Option<(Place, Definition)> {
        let file = source.file;
        let tree = file.parse_part(&file.typescript(), source.range)?;
        let node = find(file, tree.root_node(), schema)?;
        let value = part(node, "value")?;
        let call = without(
            file,
            value,
            &["strict", "strip", "passthrough", "loose", "describe"],
        );
        // The chain can start on a new line.
        let function: String = file
            .text(part(call, "function")?)
            .split_whitespace()
            .collect();
        if !["z.object", "z.strictObject", "z.looseObject"].contains(&function.as_str()) {
            return None;
        }
        let fields = children(part(call, "arguments")?).first().copied()?;
        let mut columns = Vec::new();
        for pair in children(fields) {
            let (Some(own), Some(value)) = (part(pair, "key"), part(pair, "value")) else {
                continue;
            };
            let own_name = key(file, own);
            let mut column = Column {
                field: format!("{name}.{own_name}"),
                name: own_name,
                is_explicit: false,
                place: file.place(own),
                holds: Holds::Plain,
                native: Native::default(),
            };
            column.holds = self.object_field(file, value, &column, types);
            columns.push(column);
        }
        let table = self.tables.get(name).cloned();
        let place = file.place(part(node, "name")?);
        Some((place, Definition::Row { table, columns }))
    }

    fn object_field(
        &self,
        file: File<'a>,
        value: Node<'_>,
        column: &Column,
        types: &mut Vec<RustType>,
    ) -> Holds {
        let is_whole = Cell::new(false);
        let read = |base: &Values| {
            let body = Body::new(self, file, (&column.field, base), &is_whole);
            let (steps, own) = body.schema(value).ok()?;
            Some((own, !steps.is_empty(), body.reading(&steps, value)))
        };
        if let Some((base, has_rule, _)) = read(&texts()) {
            is_whole.set(false);
            return match read(&base) {
                Some((_, _, reading)) if has_rule => {
                    own_type(column, Definition::Given(reading), types)
                }
                _ => Holds::Plain,
            };
        }
        let keeps = ["optional", "nullable", "nullish", "default", "describe"];
        let inner = without(file, value, &keeps);
        let shape = match value_of(file, inner) {
            Value::Schema(list) => listed_shape(*list),
            Value::Name(name) => Shape::Inferred(name),
            _ if file.text(inner) == "z.boolean()" => Shape::Bool,
            _ => Shape::Unknown,
        };
        self.holds(&shape, column, &BTreeSet::new(), types)
    }

    /// The rule of a type that can hold any text or number.
    fn ruled(&self, name: &str, base: Values, place: &Place) -> Definition {
        let own = Self::one(&self.types, name, &place.path);
        if let Some((path, Shape::Inferred(schema))) = own
            && let Some((_, reading)) = self.schema(schema, path)
        {
            return Definition::Given(reading);
        }
        let checked = self.checked(name, &base, &place.path);
        checked.map_or(Definition::Free(base), Definition::Given)
    }

    fn holds(
        &self,
        shape: &Shape,
        column: &Column,
        wrappers: &BTreeSet<String>,
        types: &mut Vec<RustType>,
    ) -> Holds {
        let path = &column.place.path;
        let mut named = shape;
        if let Shape::Union(parts) = shape {
            let mut others = parts.iter().filter(|part| !matches!(part, Shape::Nothing));
            if let (Some(only), None) = (others.next(), others.next()) {
                named = only;
            }
        }
        let found = self.resolve(shape, path, 0);
        if let Shape::Name(name) = named {
            let has_rule = matches!(found, Found::Plain(_)) && self.types.contains_key(name);
            if has_rule || wrappers.contains(name) {
                return Holds::Named {
                    name: name.clone(),
                    package: None,
                };
            }
        }
        match found {
            Found::Plain(_) => Holds::Plain,
            Found::Bool => Holds::Bool,
            Found::Values(values) => {
                if let Shape::Name(name) = named
                    && !name.contains('.')
                {
                    return Holds::Named {
                        name: name.clone(),
                        package: None,
                    };
                }
                own_type(column, given(&values, &column.place), types)
            }
            Found::Nothing | Found::Unknown => Holds::Unclear(UNKNOWN),
        }
    }
}

/// A type that is written in the field gets the name `Order["status"]`.
fn own_type(column: &Column, definition: Definition, types: &mut Vec<RustType>) -> Holds {
    let name = match column.field.split_once('.') {
        Some((owner, field)) => format!("{owner}[\"{field}\"]"),
        None => column.field.clone(),
    };
    let place = column.place.clone();
    types.push(RustType::new(name.clone(), place, definition));
    Holds::Named {
        name,
        package: None,
    }
}

/// The call without these methods at its end.
fn without<'n>(file: File<'_>, mut node: Node<'n>, methods: &[&str]) -> Node<'n> {
    while let Some(function) = part(node, "function")
        && let (Some(of), Some(method)) = (part(function, "object"), part(function, "property"))
        && methods.contains(&file.text(method))
    {
        node = of;
    }
    node
}

/// Every text.
pub fn texts() -> Values {
    Values::Text(Rule::any())
}

/// Every whole number, as far as a database can hold it.
pub fn numbers() -> Values {
    Values::Number(Amounts::new([(i64::MIN.into(), i64::MAX.into())]))
}

fn given(values: &BTreeSet<Literal>, place: &Place) -> Definition {
    values_of(values).map_or_else(
        || unread(place),
        |values| Definition::Given(Ok(Reading::exact(values))),
    )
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

pub fn part<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.child_by_field_name(name)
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
        "template_literal_type" => {
            let parts = inner.into_iter().map(|part| match part.kind() {
                "template_type" => children(part)
                    .first()
                    .map_or(Shape::Unknown, |ty| shape_of(file, *ty)),
                // A text, or an escape such as `\n`.
                _ => unescaped(file.text(part))
                    .map_or(Shape::Unknown, |text| Shape::Literal(Literal::Text(text))),
            });
            Shape::Template(parts.collect())
        }
        "predefined_type" => match text {
            "string" => Shape::Plain(texts()),
            "number" => Shape::Plain(numbers()),
            "boolean" => Shape::Bool,
            _ => Shape::Unknown,
        },
        "type_identifier" => match text {
            "bigint" => Shape::Plain(numbers()),
            "Buffer" | "Uint8Array" => Shape::Plain(Values::Bytes(Bytes::any())),
            _ => Shape::Name(text.to_owned()),
        },
        "nested_type_identifier" => Shape::Name(text.to_owned()),
        // `string & { readonly __brand: 'Slug' }`
        "intersection_type" => {
            let is_brand = |node: &Node<'_>| {
                let name = file.text(*node).to_lowercase();
                node.kind() == "object_type" || name.contains("brand")
            };
            let (brands, others): (Vec<_>, Vec<_>) = inner.into_iter().partition(is_brand);
            match others[..] {
                [only] if !brands.is_empty() => shape_of(file, only),
                _ => Shape::Unknown,
            }
        }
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
                    (Shape::Elements(list), Shape::Literal(Literal::Text(key))) => match &**list {
                        Shape::TypeOf(list) => Shape::Each(list.clone(), key),
                        _ => Shape::Unknown,
                    },
                    (Shape::Name(owner), Shape::Literal(Literal::Text(name))) => {
                        Shape::Field(owner.clone(), name)
                    }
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
                "Brand" | "Branded" | "Opaque" | "Tagged" => shape(0),
                "Exclude" | "Extract" => {
                    Shape::Without(Box::new(shape(0)), Box::new(shape(1)), name == "Extract")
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

pub fn value_of(file: File<'_>, node: Node<'_>) -> Value {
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
        "number" => known(whole_number(text).map(Literal::Number)),
        "unary_expression" => {
            let number = text
                .strip_prefix('-')
                .and_then(|text| whole_number(text.trim()));
            known(number.map(|number| Literal::Number(-number)))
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
        "new_expression" => {
            let is_set = part(node, "constructor").is_some_and(|name| file.text(name) == "Set");
            let list = part(node, "arguments").map(children).unwrap_or_default();
            let first = list.first().filter(|_| is_set);
            first.map_or(Value::Unknown, |first| value_of(file, *first))
        }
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
        "Object.freeze" | "Object.values" => return argument(0),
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
            native: drizzle_native(file, function, value),
        };
        Some((column, shape))
    });
    Some(Row {
        name: owner.to_owned(),
        place: file.place(name),
        table: Some(table),
        columns: columns.collect(),
        checks: BTreeMap::new(),
    })
}

/// What comes after a part of a node.
fn children_text<'t>(file: File<'t>, node: Node<'_>, after: Node<'_>) -> &'t str {
    let start = after.end_byte() - node.start_byte();
    file.text(node)
        .get(start..)
        .unwrap_or_default()
        .trim_start()
}

/// Drizzle has these for columns whose values the linter does not compare.
const BUILDERS: &[&str] = &[
    "text",
    "varchar",
    "char",
    "integer",
    "int",
    "bigint",
    "timestamp",
    "datetime",
    "date",
    "time",
    "json",
    "jsonb",
    "uuid",
    "real",
    "numeric",
    "decimal",
    "float",
    "double",
    "doublePrecision",
    "blob",
    "mysqlEnum",
];

/// Drizzle columns can be null without `notNull()`.
fn drizzle_native(file: File<'_>, table: Node<'_>, node: Node<'_>) -> Native {
    let text: String = file.text(node).split_whitespace().collect();
    let name = text.split(['(', '.']).next().unwrap_or_default();
    let whole = |bits: u32| {
        let half = 1_i128 << (bits - 1);
        Some(Basic::Whole(Amounts::new([(-half, half - 1)])))
    };
    let (is_mysql, is_unsigned) = (
        file.text(table) == "mysqlTable",
        text.contains("unsigned:true"),
    );
    let basic = match name {
        "text" | "varchar" | "char" if !text.contains("mode:") => Some(Basic::Text),
        "boolean" => Some(Basic::Bool),
        _ if is_unsigned || text.contains("mode:") => None,
        "integer" | "int" | "serial" if !is_mysql || name == "int" => whole(32),
        "smallint" | "smallserial" => whole(16),
        "tinyint" => whole(8),
        "mediumint" => whole(24),
        "bigint" | "bigserial" => whole(64),
        _ => None,
    };
    // A function of the project can choose the name of the column itself.
    let is_known = basic.is_some() || BUILDERS.contains(&name);
    let is_filled = ["notNull()", "primaryKey(", "serial("]
        .iter()
        .any(|part| text.contains(part));
    Native {
        takes_null: is_known.then_some(!is_filled),
        basic,
        is_column: is_known,
    }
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
            "text" | "varchar" | "char" => Shape::Plain(texts()),
            "integer" | "int" | "smallint" | "bigint" | "serial" | "bigserial" | "tinyint"
            | "mediumint" => Shape::Plain(numbers()),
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
