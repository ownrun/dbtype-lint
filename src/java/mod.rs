//! Read Java and Kotlin: enums, the fields of JPA entities and other rows, and tables of Exposed.

mod body;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Language, Literal, children, unescaped, values_of, whole_number};
use crate::java::body::Body;
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::stored::{Basic, Native};
use crate::values::amount::Amounts;
use crate::values::bytes::Bytes;
use crate::values::checks::{self, Step, Test};
use crate::values::rule::{Rule, Set};

const UNKNOWN: &str = "the linter does not know the type of this field";
const LIST: &str = "this field holds a list";

/// An expression, as far as it matters here.
#[derive(Debug, Clone)]
pub enum Value {
    Literal(Literal),
    Flag(bool),
    /// `Tables.ORDERS`, and also `Status::class`.
    Name(Vec<String>),
    /// `"a" + B`
    Joined(Vec<Value>),
    /// `Pattern.compile("a+")` or `Regex("a+")`
    Pattern(Box<Value>),
    /// `@Column(name = "a")` in another annotation. Kotlin has no `@` there.
    Annotation(Annotation),
    /// `{ a, b }`, and `[a, b]` in Kotlin.
    List(Vec<Value>),
    Other,
}

/// Arguments with their names. One without a name has an empty one.
type Arguments = Vec<(String, Value)>;

#[derive(Debug, Clone)]
pub struct Annotation {
    name: String,
    arguments: Arguments,
    /// In a constructor of Kotlin, `@Size` is for the parameter, and only `@field:Size` for the field.
    is_for_field: bool,
}

/// The name of a type, such as `List<Order.Status>?`.
#[derive(Debug, Clone)]
struct Ty {
    name: Vec<String>,
    arguments: Vec<Ty>,
    is_nullable: bool,
    is_array: bool,
}

/// `varchar("name", 10).nullable()`
#[derive(Debug, Clone)]
struct Call {
    name: String,
    of: Option<Ty>,
    arguments: Arguments,
    then: Vec<String>,
}

#[derive(Debug, Clone)]
struct Member {
    name: String,
    place: Place,
    ty: Option<Ty>,
    annotations: Vec<Annotation>,
    call: Option<Call>,
}

#[derive(Debug)]
struct Entry {
    name: String,
    annotations: Vec<Annotation>,
    arguments: Arguments,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Enum,
    Class,
    /// `object Orders : Table("orders")`
    Table,
}

#[derive(Debug)]
struct Class {
    shape: Shape,
    /// With the outer classes, as Java itself writes it: `Order$Status`.
    name: String,
    package: String,
    imports: Arc<Vec<String>>,
    place: Place,
    annotations: Vec<Annotation>,
    members: Vec<Member>,
    entries: Vec<Entry>,
    /// The parameters of a constructor in Kotlin.
    parameters: Vec<String>,
    /// What the base class of an Exposed table gets.
    base: Arguments,
    /// JPA reads the methods if they have the annotations.
    has_getters: bool,
    getters: Vec<Member>,
    extends: Option<Ty>,
    /// The file and the place in it, if the class has one value and code that can check it.
    checks: Option<(Arc<Path>, String, usize)>,
}

#[derive(Debug, Default)]
pub struct Java {
    classes: Vec<Class>,
    /// The class and the value of each constant.
    constants: BTreeMap<String, Vec<(String, Value)>>,
    findings: Vec<Finding>,
}

/// What a file says about all of its classes.
#[derive(Debug, Clone, Copy)]
struct Scope<'a> {
    file: File<'a>,
    package: &'a str,
    imports: &'a Arc<Vec<String>>,
    language: Language,
}

impl Java {
    pub fn read(&mut self, path: &Arc<Path>, text: &str) {
        let language = match is_kotlin(path) {
            true => Language::Kotlin,
            false => Language::Java,
        };
        let file = File { path, text };
        let Some(tree) = file.parse(&grammar(path)) else {
            return;
        };
        let (mut package, mut imports) = (String::new(), Vec::new());
        let all = children(tree.root_node());
        for node in &all {
            let words: Vec<_> = file
                .text(*node)
                .split([' ', ';', '\n', '\r'])
                .filter(|word| !word.is_empty())
                .collect();
            match (node.kind(), &words[..]) {
                ("package_declaration" | "package_header", [.., name]) => {
                    package = (*name).to_owned();
                }
                // With `as`, the name in this file is another one.
                ("import_declaration" | "import", [_, name] | [_, "static", name]) => {
                    imports.push((*name).to_owned());
                }
                _ => {}
            }
        }
        // Android keeps its tables in the app, and no SQL file has them.
        if imports.iter().any(|name| name.starts_with("androidx.room")) {
            return;
        }
        let scope = Scope {
            file,
            package: &package,
            imports: &Arc::new(imports),
            language,
        };
        self.read_body(scope, &all, "", None);
    }

    /// The declarations in a file or a class.
    fn read_body(
        &mut self,
        scope: Scope<'_>,
        nodes: &[Node<'_>],
        outer: &str,
        mut class: Option<&mut Class>,
    ) {
        let file = scope.file;
        for node in nodes.iter().copied() {
            match node.kind() {
                "class_declaration"
                | "record_declaration"
                | "enum_declaration"
                | "interface_declaration"
                | "object_declaration" => self.read_class(scope, node, outer),
                "enum_body_declarations" | "class_body" => {
                    self.read_body(scope, &children(node), outer, class.as_deref_mut());
                }
                "companion_object" => {
                    let bodies: Vec<_> = children(node)
                        .into_iter()
                        .filter(|node| node.kind() == "class_body")
                        .flat_map(children)
                        .collect();
                    self.read_body(scope, &bodies, outer, None);
                }
                "field_declaration" | "constant_declaration" => {
                    let words = modifiers(file, node);
                    let has = |word: &str| words.iter().any(|one| one == word);
                    let is_constant = has("static") || node.kind() == "constant_declaration";
                    let Some(ty) = node.child_by_field_name("type") else {
                        continue;
                    };
                    let annotations = annotations(file, node, true);
                    for one in node.children_by_field_name("declarator", &mut node.walk()) {
                        let Some(name) = one.child_by_field_name("name") else {
                            continue;
                        };
                        let own = file.text(name).to_owned();
                        if is_constant {
                            let value = one.child_by_field_name("value");
                            let value = value.map_or(Value::Other, |value| value_of(file, value));
                            self.add_constant(own, outer, value);
                            continue;
                        }
                        // `String tags[]`
                        let end = one.child_by_field_name("dimensions").map_or("", |_| "[]");
                        let member = Member {
                            name: own,
                            place: file.place(name),
                            ty: ty_of(&format!("{}{end}", file.text(ty))),
                            annotations: annotations.clone(),
                            call: None,
                        };
                        if let Some(class) = class.as_deref_mut().filter(|_| !has("transient")) {
                            class.members.push(member);
                        }
                    }
                }
                "property_declaration" => {
                    let parts = children(node);
                    let Some(at) = parts
                        .iter()
                        .position(|node| node.kind() == "variable_declaration")
                    else {
                        continue;
                    };
                    let named = parts.get(at).map(|node| children(*node));
                    let Some([name, rest @ ..]) = named.as_deref() else {
                        continue;
                    };
                    let has = |kind: &str| parts.iter().any(|node| node.kind() == kind);
                    let value = parts.get(at + 1).filter(|node| {
                        !["getter", "setter", "property_delegate"].contains(&node.kind())
                    });
                    let own = file.text(*name).to_owned();
                    if let Some(value) = value {
                        self.add_constant(own.clone(), outer, value_of(file, *value));
                    }
                    // A property with a getter has no value of its own.
                    let is_made = value.is_none() && has("getter") || has("property_delegate");
                    if let Some(class) = class.as_deref_mut().filter(|_| !is_made) {
                        class.members.push(Member {
                            name: own,
                            place: file.place(*name),
                            ty: rest.last().and_then(|ty| ty_of(file.text(*ty))),
                            annotations: annotations(file, node, true),
                            call: value.and_then(|value| call_of(file, *value)),
                        });
                    }
                }
                "method_declaration" => {
                    if let Some(class) = class.as_deref_mut() {
                        let annotations = annotations(file, node, true);
                        class.has_getters |= annotations.iter().any(Annotation::is_column);
                        class.getters.extend(getter(file, node, annotations));
                    }
                }
                "ERROR" => {
                    let text = file.text(node);
                    if ["enum class ", "@Entity", "@Table"]
                        .iter()
                        .any(|one| text.contains(one))
                    {
                        self.findings.push(file.unread(node, scope.language));
                    }
                }
                _ => {}
            }
        }
    }

    fn add_constant(&mut self, name: String, outer: &str, value: Value) {
        let owner = outer.rsplit('$').next().unwrap_or(outer).to_owned();
        self.constants.entry(name).or_default().push((owner, value));
    }

    fn read_class(&mut self, scope: Scope<'_>, node: Node<'_>, outer: &str) {
        let file = scope.file;
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        let own = file.text(name);
        let full = match outer {
            "" => own.to_owned(),
            outer => format!("{outer}${own}"),
        };
        let parts = children(node);
        let words = modifiers(file, node);
        let is_enum = node.kind() == "enum_declaration" || words.iter().any(|word| word == "enum");
        let base = (node.kind() == "object_declaration")
            .then(|| table_base(file, &parts))
            .flatten();
        let mut class = Class {
            shape: match (is_enum, &base) {
                (true, _) => Shape::Enum,
                (_, Some(_)) => Shape::Table,
                _ => Shape::Class,
            },
            name: full.clone(),
            package: scope.package.to_owned(),
            imports: Arc::clone(scope.imports),
            place: file.place(name),
            annotations: annotations(file, node, true),
            members: Vec::new(),
            entries: Vec::new(),
            parameters: Vec::new(),
            base: base.unwrap_or_default(),
            has_getters: false,
            getters: Vec::new(),
            extends: extended(file, node, &parts),
            checks: None,
        };
        // An error in a method does not matter.
        let is_row = class.shape == Shape::Table || class.table().is_some();
        if node.has_error() && (is_enum || is_row) && !errors_are_in_code(node) {
            return self.findings.push(file.unread(name, scope.language));
        }
        for part in &parts {
            match part.kind() {
                "formal_parameters" => {
                    for one in children(*part) {
                        let ty = one.child_by_field_name("type");
                        if let Some(name) = one.child_by_field_name("name") {
                            class.members.push(Member {
                                name: file.text(name).to_owned(),
                                place: file.place(name),
                                ty: ty.and_then(|ty| ty_of(file.text(ty))),
                                annotations: annotations(file, one, true),
                                call: None,
                            });
                        }
                    }
                }
                "primary_constructor" => {
                    let all = children(*part).into_iter().flat_map(children);
                    for one in all.filter(|node| node.kind() == "class_parameter") {
                        self::parameter(file, one, &mut class);
                    }
                }
                "enum_body" | "enum_class_body" => {
                    let body = children(*part);
                    let entries = body
                        .iter()
                        .filter(|node| ["enum_constant", "enum_entry"].contains(&node.kind()));
                    class.entries = entries.filter_map(|node| entry(file, *node)).collect();
                    self.read_body(scope, &body, &full, Some(&mut class));
                }
                "class_body" | "interface_body" => {
                    self.read_body(scope, &children(*part), &full, Some(&mut class));
                }
                _ => {}
            }
        }
        // With annotations on both, `@Access` decides.
        let mut fields = class.members.iter().flat_map(|one| &one.annotations);
        if class.has_getters && !fields.any(Annotation::is_column) {
            class.members = std::mem::take(&mut class.getters);
            class.has_getters = false;
        }
        let bodies = parts.iter().filter(|part| part.kind() == "class_body");
        let has_code =
            |part: Node<'_>| !["field_declaration", "companion_object"].contains(&part.kind());
        if class.members.len() == 1 && bodies.flat_map(|body| children(*body)).any(has_code) {
            let (path, text) = (Arc::clone(file.path), file.text.to_owned());
            class.checks = Some((path, text, name.start_byte()));
        }
        self.classes.push(class);
    }

    /// The types of all files.
    pub fn finish(self) -> (Vec<RustType>, Vec<Finding>) {
        let mut found = Vec::new();
        for class in &self.classes {
            if class.shape == Shape::Enum {
                let mut add = |name: String, definition: Definition| {
                    found.push(RustType::new(name, class.place.clone(), definition));
                };
                let exact = |values: Values| Definition::Given(Ok(Reading::exact(values)));
                let names = class.entries.iter().map(|one| one.name.clone());
                let names = Values::Text(Rule::listed(names));
                add(by_name(class), exact(names));
                let last = i128::try_from(class.entries.len()).unwrap_or(i128::MAX) - 1;
                add(
                    by_number(class),
                    exact(Values::Number(Amounts::new([(0, last)]))),
                );
                add(class.name.clone(), Definition::Ways(self.ways(class)));
            } else if class.table().is_none()
                && let [only] = &class.members[..]
                && let Some(base) = only.ty.as_ref().and_then(basic)
            {
                // Such as `value class Slug(val value: String)`.
                let definition = match self.checked(class, only, &base) {
                    Some(Ok(steps)) if !steps.is_empty() => {
                        Definition::Given(checks::reading(&steps, (&base, &base), &class.place))
                    }
                    Some(Err(err)) => Definition::Given(Err(err)),
                    _ => Definition::Free(base),
                };
                let ty = RustType::new(class.name.clone(), class.place.clone(), definition);
                found.push(ty);
            }
        }
        // Code that names its tables also has classes for requests, with fewer values.
        let is_named = |class: &Class| class.shape == Shape::Table || class.table().is_some();
        let names_tables = self.classes.iter().any(is_named);
        // Two entities can have one table and one base class.
        let mut inherited = BTreeSet::new();
        for class in &self.classes {
            let is_row = match names_tables {
                true => is_named(class) && !class.has_getters,
                false => class.shape == Shape::Class && class.members.len() > 1,
            };
            if !is_row {
                continue;
            }
            // A table with a name that the linter cannot read could be any.
            let Ok(table) = self.table(class) else {
                continue;
            };
            let mut columns = Vec::new();
            for member in &class.members {
                match class.shape {
                    Shape::Table => columns.extend(self.exposed(class, member)),
                    _ => self.columns(
                        class,
                        member,
                        &Names::new(),
                        &mut (&mut columns, &mut found),
                    ),
                }
            }
            for (base, member, names) in self.inherited(class) {
                let table = table.as_ref().unwrap_or(&class.name).clone();
                if inherited.insert((table, &base.name, &member.name)) {
                    self.columns(base, member, &names, &mut (&mut columns, &mut found));
                }
            }
            let definition = Definition::Row { table, columns };
            let ty = RustType::new(class.name.clone(), class.place.clone(), definition);
            found.push(ty);
        }
        (found, self.findings)
    }

    /// What the constructor of a class with one value checks.
    fn checked(
        &self,
        class: &Class,
        member: &Member,
        base: &Values,
    ) -> Option<Result<Vec<Step>, Unreadable>> {
        let (path, text, at) = class.checks.as_ref()?;
        let file = File { path, text };
        let tree = file.parse(&grammar(path))?;
        let name = tree.root_node().descendant_for_byte_range(*at, *at)?;
        let mut body = Body {
            file,
            field: &member.name,
            is_text: matches!(base, Values::Text(_)),
            literal: &|value| self.literal(value, class, 0),
            pattern: &|value| self.pattern(value, class),
            names: BTreeSet::new(),
        };
        Some(body.steps(name.parent()?))
    }

    /// The names in `@AttributeOverride(name = "city", column = @Column(name = "home_city"))`.
    /// Nothing if one of them cannot be read.
    fn overrides(&self, all: &[Annotation], class: &Class) -> Option<Names> {
        let lists = all.iter().filter(|one| one.name == "AttributeOverrides");
        let lists = lists.flat_map(|one| one.arguments.iter().map(|(_, value)| value));
        let inner = lists.flat_map(|value| match value {
            Value::List(all) => &all[..],
            one => std::slice::from_ref(one),
        });
        let inner = inner.map(|value| match value {
            Value::Annotation(one) => Some(one),
            _ => None,
        });
        let own = all.iter().filter(|one| one.name == "AttributeOverride");
        let all = own.map(Some).chain(inner);
        let names = all.map(|one| {
            let one = one?;
            let field = self.text(one.argument(&["name"])?, class, 0)?;
            let Value::Annotation(column) = one.argument(&["column"])? else {
                return None;
            };
            let name = column.argument(&["name"]);
            let name = name.map(|name| self.text(name, class, 0).ok_or(()));
            Some((field, name.transpose().ok()?))
        });
        let names = names.collect::<Option<Vec<_>>>()?.into_iter();
        Some(
            names
                .filter_map(|(field, name)| Some((field, name?)))
                .collect(),
        )
    }

    /// The columns of a field: one, or those of the class that it embeds.
    fn columns(
        &self,
        class: &Class,
        member: &Member,
        names: &Names,
        all: &mut (&mut Vec<Column>, &mut Vec<RustType>),
    ) {
        let is_embeddable = |one: &&Class| one.has(&["Embeddable"]) && !one.has_getters;
        let inner = member.ty.as_ref().filter(|ty| !ty.is_array);
        let inner = inner.and_then(|ty| self.find(&ty.name, class));
        let Some(inner) = inner.filter(is_embeddable) else {
            let Some(mut column) = self.column(class, member, all.1) else {
                return;
            };
            if let Some(name) = names.get(&member.name) {
                column.name.clone_from(name);
                column.is_explicit = true;
                column.native.is_column = true;
            }
            // All columns of an embedded class that is not there are NULL.
            if class.has(&["Embeddable"]) {
                column.native.takes_null = None;
            }
            return all.0.push(column);
        };
        let Some(mut own) = self.overrides(&member.annotations, class) else {
            return;
        };
        let start = format!("{}.", member.name);
        let outer = names.iter().filter_map(|(field, name)| {
            let field = field.strip_prefix(&start)?;
            Some((field.to_owned(), name.clone()))
        });
        own.extend(outer);
        let inner_most = inner.members.iter();
        // A class cannot embed itself.
        inner_most
            .filter(|one| one.ty.as_ref().is_none_or(|ty| ty.last() != class.name))
            .for_each(|one| self.columns(inner, one, &own, all));
    }

    /// The fields that an entity gets from its base classes, with the class of each and the names
    /// that the classes below give them.
    fn inherited<'a>(&'a self, class: &'a Class) -> Vec<(&'a Class, &'a Member, Names)> {
        let mut renamed = Names::new();
        let mut names: BTreeSet<_> = class.members.iter().map(|one| &one.name).collect();
        let mut found = Vec::new();
        let mut own = class;
        let is_entity = class.shape == Shape::Class && class.has(&["Entity"]);
        for _ in 0..9 {
            let base = own.extends.as_ref().filter(|_| is_entity);
            let base = base.and_then(|base| self.find(&base.name, own));
            // The fields of another entity can be in its own table.
            let Some(base) = base.filter(|one| !one.has(&["Entity"])) else {
                break;
            };
            let Some(new) = self.overrides(&own.annotations, own) else {
                break;
            };
            for (field, name) in new {
                renamed.entry(field).or_insert(name);
            }
            if base.has(&["MappedSuperclass"]) && !base.has_getters {
                let new = base.members.iter().filter(|one| names.insert(&one.name));
                found.extend(new.map(|one| (base, one, renamed.clone())));
            }
            own = base;
        }
        found
    }

    /// The table that the code names. Nothing if it has the name of the class.
    fn table(&self, class: &Class) -> Result<Option<String>, ()> {
        let value = match class.shape {
            Shape::Table => class.base.first().map(|(_, value)| value),
            _ => {
                let of = |name: &str| class.annotations.iter().find(|one| one.name == name);
                let named = class
                    .table()
                    .and_then(|one| one.argument(&["name", "value"]));
                named.or_else(|| of("Entity")?.argument(&["name"]))
            }
        };
        value
            .map(|value| self.text(value, class, 0).ok_or(()))
            .transpose()
    }

    /// Every way that code could write the enum: as its names, or as a text or number of each value.
    fn ways(&self, class: &Class) -> Vec<Values> {
        let all = &class.entries;
        let names = || all.iter().map(|one| Some(Literal::Text(one.name.clone())));
        let mut ways: Vec<BTreeSet<Literal>> = Vec::new();
        let mut add = |way: Option<BTreeSet<Literal>>| {
            ways.extend(way.filter(|way| way.len() == all.len()));
        };
        add(names().collect());
        let lower = all.iter().map(|one| Literal::Text(one.name.to_lowercase()));
        add(Some(lower.collect()));
        let most = all.iter().map(|one| one.arguments.len()).max().unwrap_or(0);
        for at in 0..most.max(class.parameters.len()) {
            let parameter = class.parameters.get(at);
            let of = |entry: &Entry| {
                let named = entry
                    .arguments
                    .iter()
                    .find(|(name, _)| Some(name) == parameter);
                let placed = entry.arguments.get(at).filter(|(name, _)| name.is_empty());
                self.literal(&named.or(placed)?.1, class, 0)
            };
            add(all.iter().map(of).collect());
        }
        let written = ["JsonProperty", "SerialName", "SerializedName", "Json"];
        let is_written = |one: &Annotation| written.contains(&one.name.as_str());
        if all.iter().any(|one| one.annotations.iter().any(is_written)) {
            let of = |entry: &Entry| {
                let annotation = entry.annotations.iter().find(|one| is_written(one));
                match annotation {
                    Some(one) => self.literal(one.argument(&["value", "name"])?, class, 0),
                    None => Some(Literal::Text(entry.name.clone())),
                }
            };
            add(all.iter().map(of).collect());
        }
        ways.sort();
        ways.dedup();
        ways.iter().filter_map(values_of).collect()
    }

    fn literal(&self, value: &Value, class: &Class, depth: u8) -> Option<Literal> {
        match value {
            Value::Literal(literal) => Some(literal.clone()),
            Value::Joined(parts) => {
                let parts = parts.iter().map(|part| self.text(part, class, depth));
                parts.collect::<Option<String>>().map(Literal::Text)
            }
            Value::Name(path) if depth < 9 => {
                let near = self.constants(path, class);
                let found = near.iter().map(|one| self.literal(one, class, depth + 1));
                let found = found.collect::<Option<BTreeSet<_>>>()?;
                // Two classes of one name have to agree.
                found.first().filter(|_| found.len() == 1).cloned()
            }
            _ => None,
        }
    }

    /// The constants that a name can mean in a class.
    fn constants(&self, path: &[String], class: &Class) -> Vec<&Value> {
        let owner = path.iter().rev().nth(1);
        let all = path.last().and_then(|name| self.constants.get(name));
        let all = all.map(Vec::as_slice).unwrap_or_default();
        let own = class.name.rsplit('$').next();
        let is_own = |(of, _): &&(String, Value)| match owner {
            Some(owner) => of == owner,
            None => Some(of.as_str()) == own,
        };
        let mut near: Vec<_> = all.iter().filter(is_own).collect();
        if near.is_empty() && owner.is_none() {
            near = all.iter().collect();
        }
        near.into_iter().map(|(_, value)| value).collect()
    }

    /// The text of a pattern, or of a text that Java takes as one.
    fn pattern(&self, value: &Value, class: &Class) -> Option<String> {
        let value = match value {
            Value::Name(path) => match self.constants(path, class)[..] {
                [only] => only,
                _ => return None,
            },
            value => value,
        };
        match value {
            Value::Pattern(inner) => self.text(inner, class, 0),
            value => self.text(value, class, 0),
        }
    }

    fn text(&self, value: &Value, class: &Class, depth: u8) -> Option<String> {
        match self.literal(value, class, depth)? {
            Literal::Text(text) => Some(text),
            Literal::Number(_) => None,
        }
    }

    /// The class that a name means in another class.
    fn find(&self, name: &[String], class: &Class) -> Option<&Class> {
        let (first, wanted) = (name.first()?, name.join("$"));
        let only = |is_it: &dyn Fn(&Class) -> bool| {
            let mut all = self.classes.iter().filter(|one| is_it(one));
            all.next().filter(|_| all.next().is_none())
        };
        let full = |one: &Class| format!("{}.{}", one.package, one.name.replace('$', "."));
        // From the inside out, as the compiler looks.
        let mut outer = Some(class.name.as_str());
        while let Some(own) = outer {
            let nested = format!("{own}${wanted}");
            let is_it = |one: &Class| one.name == nested && one.place.path == class.place.path;
            if let Some(found) = only(&is_it) {
                return Some(found);
            }
            outer = own.rsplit_once('$').map(|(outer, _)| outer);
        }
        let imported = class
            .imports
            .iter()
            .find(|one| one.rsplit('.').next() == Some(first.as_str()));
        if let Some(imported) = imported {
            let rest = name.iter().skip(1).map(|part| format!(".{part}"));
            let wanted = format!("{imported}{}", rest.collect::<String>());
            return only(&|one| full(one) == wanted);
        }
        only(&|one| one.name == wanted && one.package == class.package)
            .or_else(|| only(&|one| full(one) == name.join(".")))
            .or_else(|| {
                let packages = class
                    .imports
                    .iter()
                    .filter_map(|one| one.strip_suffix(".*"));
                let packages: Vec<_> = packages.collect();
                only(&|one| one.name == wanted && packages.contains(&one.package.as_str()))
            })
    }

    /// A field of a class. Its rules become a type of their own.
    fn column(&self, class: &Class, member: &Member, found: &mut Vec<RustType>) -> Option<Column> {
        const OTHER: &[&str] = &[
            "Transient",
            "OneToMany",
            "ManyToOne",
            "OneToOne",
            "ManyToMany",
            "ManyToAny",
            "Any",
            "ElementCollection",
            "Embedded",
            "EmbeddedId",
            "Formula",
            "JoinColumn",
            "JoinColumns",
            "JoinFormula",
            "MappedCollection",
            "Relation",
        ];
        let of = |names: &[&str]| {
            let mut all = member.annotations.iter();
            all.find(|one| names.contains(&one.name.as_str()))
        };
        let tag = of(&["Column", "TableField", "TableId", "MappedProperty"]);
        let is_elsewhere = tag.is_some_and(|tag| {
            tag.argument(&["table"]).is_some()
                || matches!(tag.argument(&["exist"]), Some(Value::Flag(false)))
        });
        if of(OTHER).is_some() || is_elsewhere {
            return None;
        }
        let explicit = tag.and_then(|tag| tag.argument(&["name", "value"]));
        let explicit = match explicit {
            Some(value) => Some(self.text(value, class, 0)?).filter(|name| !name.is_empty()),
            None => None,
        };
        let is_entity = class.has(&["Entity", "MappedSuperclass", "Embeddable"]);
        let mut ty = member.ty.as_ref();
        if let Some(inner) = ty.filter(|ty| ty.last() == "Optional") {
            ty = inner.arguments.first();
        }
        let base = ty.and_then(basic);
        let is_bool =
            ty.is_some_and(|ty| ["boolean", "Boolean"].contains(&ty.last()) && !ty.is_array);
        let lists = [
            "List",
            "Set",
            "Map",
            "Collection",
            "MutableList",
            "MutableSet",
            "EnumSet",
        ];
        let holds = match (ty, &base) {
            (_, Some(base)) => Holds::Basic(base.clone()),
            _ if is_bool => Holds::Bool,
            (Some(ty), _) if ty.is_array || lists.contains(&ty.last()) => Holds::Unclear(LIST),
            (Some(ty), _) => match self.find(&ty.name, class) {
                Some(found) if found.shape == Shape::Enum && is_entity => {
                    self.enumerated(member, found)
                }
                Some(found) => named(found, found.name.clone()),
                None => Holds::Unclear(UNKNOWN),
            },
            (None, _) => Holds::Unclear(UNKNOWN),
        };
        let mut column = Column {
            field: format!("{}.{}", class.name, member.name),
            is_explicit: explicit.is_some(),
            name: explicit.unwrap_or_else(|| member.name.clone()),
            place: member.place.clone(),
            holds,
            native: Native {
                takes_null: ty
                    .filter(|_| is_entity)
                    .and_then(|ty| ty.takes_null(is_kotlin(&class.place.path))),
                basic: match (&base, is_bool) {
                    (Some(base), _) => Some(Basic::of(base)),
                    (_, true) => Some(Basic::Bool),
                    _ => None,
                },
                is_column: tag.is_some_and(|tag| tag.argument(&["name", "value"]).is_some()),
            },
        };
        // A converter can write a text as something else.
        let is_converted = |one: &Annotation| CONVERTERS.contains(&one.name.as_str());
        if member.annotations.iter().any(is_converted)
            && !matches!(column.holds, Holds::Named { .. })
        {
            column.holds = Holds::Unclear("a converter writes the values of this field");
            column.native.basic = None;
        }
        // Hibernate checks these before it stores a row.
        if let (Holds::Basic(base), true) = (&column.holds, is_entity)
            && let Some(reading) = self.rules(class, member, base)
        {
            let place = member.place.clone();
            let ty = RustType::new(column.field.clone(), place, Definition::Given(reading));
            // Several entities can have the same base class.
            if !found
                .iter()
                .any(|one| one.name == ty.name && one.place == ty.place)
            {
                found.push(ty);
            }
            column.holds = named(class, column.field.clone());
        }
        Some(column)
    }

    /// How JPA stores the enum in this field.
    fn enumerated(&self, member: &Member, found: &Class) -> Holds {
        let of = |name: &str| member.annotations.iter().find(|one| one.name == name);
        let is_converted = CONVERTERS.iter().any(|name| of(name).is_some());
        // `@Converter(autoApply = true)` and `@EnumeratedValue` say it in another place.
        let is_automatic = self.classes.iter().any(|one| {
            let mut all = one.annotations.iter();
            all.any(|one| {
                matches!(one.argument(&["autoApply"]), Some(Value::Flag(true)))
                    || one.argument(&["defaultForType"]).is_some()
            })
        });
        let mut members = found.members.iter().flat_map(|one| &one.annotations);
        if is_converted || is_automatic || members.any(|one| one.name == "EnumeratedValue") {
            return named(found, found.name.clone());
        }
        let way = of("Enumerated").and_then(|one| one.argument(&["value"]));
        match way {
            None => named(found, by_number(found)),
            Some(Value::Name(path)) => match path.last().map(String::as_str) {
                Some("STRING") => named(found, by_name(found)),
                Some("ORDINAL") => named(found, by_number(found)),
                _ => Holds::Unclear(UNKNOWN),
            },
            Some(_) => Holds::Unclear(UNKNOWN),
        }
    }

    /// `val status = enumerationByName("status", 10, Status::class)`
    fn exposed(&self, class: &Class, member: &Member) -> Option<Column> {
        let call = member.call.as_ref()?;
        let name = self.text(&call.arguments.first()?.1, class, 0)?;
        let whole = |bits: u32| {
            let most = 1_i128 << (bits - 1);
            Some(Values::Number(Amounts::new([(-most, most - 1)])))
        };
        let base = match call.name.as_str() {
            "varchar" | "char" | "text" | "mediumText" | "largeText" => {
                Some(Values::Text(Rule::any()))
            }
            "byte" => whole(8),
            "short" => whole(16),
            "integer" => whole(32),
            "long" => whole(64),
            _ => None,
        };
        let known = [
            "bool",
            "enumeration",
            "enumerationByName",
            "customEnumeration",
            "reference",
            "optReference",
            "uuid",
            "decimal",
            "float",
            "double",
            "binary",
            "blob",
            "date",
            "datetime",
            "time",
            "timestamp",
            "timestampWithTimeZone",
            "duration",
            "json",
            "jsonb",
        ];
        let of_enum = || {
            let class_of = call.arguments.iter().find_map(|(_, value)| match value {
                Value::Name(path) => path.strip_suffix(&["class".to_owned()]),
                _ => None,
            });
            let name = call.of.as_ref().map(|ty| &ty.name[..]).or(class_of)?;
            self.find(name, class)
                .filter(|one| one.shape == Shape::Enum)
        };
        let is_changed = call.then.iter().any(|one| one == "transform");
        let holds = match (call.name.as_str(), &base) {
            _ if is_changed => Holds::Unclear("a function changes the values of this field"),
            (_, Some(base)) => Holds::Basic(base.clone()),
            ("bool", _) => Holds::Bool,
            (way @ ("enumeration" | "enumerationByName"), _) => match of_enum() {
                Some(found) if way == "enumeration" => named(found, by_number(found)),
                Some(found) => named(found, by_name(found)),
                None => Holds::Unclear(UNKNOWN),
            },
            _ => Holds::Unclear(UNKNOWN),
        };
        let is_nullable =
            call.name == "optReference" || call.then.iter().any(|one| one == "nullable");
        Some(Column {
            field: format!("{}.{}", class.name, member.name),
            name,
            is_explicit: true,
            place: member.place.clone(),
            holds,
            native: Native {
                takes_null: is_nullable.then_some(true),
                basic: match call.name.as_str() {
                    "bool" => Some(Basic::Bool),
                    _ => base.as_ref().map(Basic::of),
                }
                .filter(|_| !is_changed),
                is_column: base.is_some() || known.contains(&call.name.as_str()),
            },
        })
    }

    /// `@Size(max = 20)` and the others of Jakarta Validation.
    fn rules(
        &self,
        class: &Class,
        member: &Member,
        base: &Values,
    ) -> Option<Result<Reading, Unreadable>> {
        /// They check nothing.
        const PLAIN: &[&str] = &[
            "Column",
            "Id",
            "GeneratedValue",
            "Basic",
            "Lob",
            "Version",
            "NotNull",
            "NonNull",
            "Nonnull",
            "Nullable",
            "CreationTimestamp",
            "UpdateTimestamp",
            "CreatedBy",
            "LastModifiedBy",
            "CreatedDate",
            "LastModifiedDate",
            "ColumnDefault",
            "Comment",
            "JsonProperty",
            "JsonIgnore",
            "Schema",
            "Getter",
            "Setter",
            "Default",
            "Exclude",
            "Include",
            "ToString",
            "EqualsAndHashCode",
            "NaturalId",
            "Access",
            "SequenceGenerator",
            "GenericGenerator",
            "TableGenerator",
            "Audited",
            "NotAudited",
            "Deprecated",
            "Serial",
            "SuppressWarnings",
            "JvmField",
            "ApiModelProperty",
            "Generated",
            "Immutable",
        ];
        let is_text = matches!(base, Values::Text(_));
        let mut has_rule = false;
        let mut all = Test::Always;
        for one in member.annotations.iter().filter(|one| one.is_for_field) {
            if PLAIN.contains(&one.name.as_str()) {
                continue;
            }
            let number = |names: &[&str]| match self.literal(one.argument(names)?, class, 0)? {
                Literal::Number(number) => Some(number),
                Literal::Text(_) => None,
            };
            // An argument that cannot be read is no missing one.
            let limit = |name: &str, other: i128| match one.argument(&[name]) {
                Some(_) => number(&[name]),
                None => Some(other),
            };
            let least = |least: i128| Some(Test::number(&Amounts::from(least)));
            let most = |most: i128| Some(Test::number(&Amounts::to(most)));
            let has_group = one.argument(&["groups"]).is_some();
            let test = match one.name.as_str() {
                _ if has_group => None,
                "Size" | "Length" if is_text => limit("min", 0)
                    .zip(limit("max", i32::MAX.into()))
                    .map(|sizes| Test::units(Amounts::new([sizes]), 2, member.place.clone())),
                "NotEmpty" if is_text => Some(Test::length(&Amounts::from(1))),
                // `trim` of Java takes away all up to the space.
                "NotBlank" if is_text => Some(Test::every(&Set::of(|c| c <= ' ')).not()),
                "Pattern" if is_text && one.argument(&["flags"]).is_none() => one
                    .argument(&["regexp"])
                    .and_then(|value| self.text(value, class, 0))
                    .and_then(|text| Test::java_pattern(&text)),
                "Min" if !is_text => number(&["value"]).and_then(least),
                "Max" if !is_text => number(&["value"]).and_then(most),
                "Positive" if !is_text => least(1),
                "PositiveOrZero" if !is_text => least(0),
                "Negative" if !is_text => most(-1),
                "NegativeOrZero" if !is_text => most(0),
                _ => None,
            };
            has_rule |= test.is_some();
            all = all.and(test.unwrap_or_else(|| {
                Test::Unread(Unreadable {
                    what: format!("cannot read the check `@{}`", one.name),
                    place: member.place.clone(),
                })
            }));
        }
        has_rule.then(|| checks::reading(&[Step::Must(all)], (base, base), &member.place))
    }
}

/// With these, other code decides what the database gets.
const CONVERTERS: &[&str] = &["Convert", "Type", "JdbcTypeCode", "JdbcType", "JavaType"];

fn named(class: &Class, name: String) -> Holds {
    Holds::Named {
        name,
        package: Some(class.place.path.to_string_lossy().into_owned()),
    }
}

fn by_name(class: &Class) -> String {
    format!("{} by name", class.name)
}

fn by_number(class: &Class) -> String {
    format!("{} by number", class.name)
}

/// The columns that other classes give to fields.
type Names = BTreeMap<String, String>;

impl Class {
    fn has(&self, wanted: &[&str]) -> bool {
        let mut all = self.annotations.iter();
        all.any(|one| wanted.contains(&one.name.as_str()))
    }

    /// The annotation that makes it a table.
    fn table(&self) -> Option<&Annotation> {
        let names = ["Table", "TableName", "MappedEntity", "Entity"];
        let find = |name: &&str| self.annotations.iter().find(|one| one.name == **name);
        names.iter().find_map(find)
    }
}

impl Annotation {
    /// JPA reads the fields or the methods, whichever have these.
    fn is_column(&self) -> bool {
        let names = ["Id", "Column", "Enumerated", "Basic", "Convert", "Access"];
        names.contains(&self.name.as_str())
    }

    fn argument(&self, names: &[&str]) -> Option<&Value> {
        let is_it =
            |name: &str| names.contains(&name) || name.is_empty() && names.contains(&"value");
        let mut all = self.arguments.iter();
        all.find(|(name, _)| is_it(name)).map(|(_, value)| value)
    }
}

impl Ty {
    fn last(&self) -> &str {
        self.name.last().map_or("", String::as_str)
    }

    /// Hibernate fails if a primitive field gets NULL. `Int` in Kotlin is one, and `Int?` is not.
    fn takes_null(&self, is_kotlin: bool) -> Option<bool> {
        let primitive: &[&str] = match is_kotlin {
            true => &[
                "Int", "Long", "Short", "Byte", "Boolean", "Double", "Float", "Char",
            ],
            false => &[
                "int", "long", "short", "byte", "boolean", "double", "float", "char",
            ],
        };
        match primitive.contains(&self.last()) {
            _ if self.is_nullable => Some(true),
            true if !self.is_array => Some(false),
            // Kotlin has no NULL here, but Hibernate stores it without a word.
            _ => (!is_kotlin).then_some(true),
        }
    }
}

pub fn grammar(path: &Path) -> tree_sitter::Language {
    match is_kotlin(path) {
        true => tree_sitter_kotlin_ng::LANGUAGE.into(),
        false => tree_sitter_java::LANGUAGE.into(),
    }
}

pub fn is_kotlin(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "kt")
}

/// All values of a type of the language.
fn basic(ty: &Ty) -> Option<Values> {
    if ty.is_array {
        return (ty.last() == "byte").then(|| Values::Bytes(Bytes::any()));
    }
    let whole = |bits: u32| {
        let most = 1_i128 << (bits - 1);
        Some(Values::Number(Amounts::new([(-most, most - 1)])))
    };
    match ty.last() {
        "String" | "CharSequence" => Some(Values::Text(Rule::any())),
        "ByteArray" => Some(Values::Bytes(Bytes::any())),
        "byte" | "Byte" => whole(8),
        "short" | "Short" => whole(16),
        "int" | "Integer" | "Int" => whole(32),
        "long" | "Long" => whole(64),
        _ => None,
    }
}

/// Read `Map<String, Order.Status>?`, `byte @Size []` or `int[]`.
fn ty_of(text: &str) -> Option<Ty> {
    let text = text.trim();
    let text = ["out ", "in ", "? extends ", "? super "]
        .iter()
        .find_map(|start| text.strip_prefix(start))
        .unwrap_or(text)
        .trim();
    let (text, is_nullable) = match text.strip_suffix('?') {
        Some(text) => (text, true),
        None => (text, false),
    };
    let is_array = text.ends_with(']');
    let end = text.find(['<', '[', ' ', '@']).unwrap_or(text.len());
    let (name, rest) = text.split_at_checked(end)?;
    let is_name = |c: char| c.is_alphanumeric() || ['_', '.', '$', '`'].contains(&c);
    if name.is_empty() || !name.chars().all(is_name) {
        return None;
    }
    let mut arguments = Vec::new();
    if let Some(inner) = rest.trim().strip_prefix('<') {
        let (mut depth, mut start) = (0_i32, 0);
        for (at, c) in inner.char_indices() {
            match c {
                '<' => depth += 1,
                ',' | '>' if depth == 0 => {
                    arguments.push(ty_of(inner.get(start..at)?)?);
                    start = at + 1;
                    if c == '>' {
                        break;
                    }
                }
                '>' => depth -= 1,
                _ => {}
            }
        }
    }
    Some(Ty {
        name: name.split('.').map(str::to_owned).collect(),
        arguments,
        is_nullable,
        is_array,
    })
}

/// `"a $name"` and `"a ${name}"` in Kotlin. The grammar does not see each of them.
pub fn has_variable(file: File<'_>, node: Node<'_>) -> bool {
    let mut parts = file.text(node).split('$').skip(1);
    is_kotlin(file.path)
        && parts.any(|rest| rest.starts_with(|c: char| c.is_alphabetic() || "_{`".contains(c)))
}

pub fn value_of(file: File<'_>, node: Node<'_>) -> Value {
    let text = file.text(node).trim();
    // Kotlin takes `"""a\b"""` as it is.
    if node.kind() == "multiline_string_literal" {
        let inner = text
            .strip_prefix("\"\"\"")
            .and_then(|text| text.strip_suffix("\"\"\""));
        return inner
            .filter(|_| !has_variable(file, node))
            .map_or(Value::Other, |text| {
                Value::Literal(Literal::Text(text.to_owned()))
            });
    }
    match node.kind() {
        "annotation" => {
            return annotation(file, node, true).map_or(Value::Other, Value::Annotation);
        }
        "element_value_array_initializer" | "collection_literal" => {
            let all = children(node).into_iter();
            return Value::List(all.map(|one| value_of(file, one)).collect());
        }
        "method_invocation" | "call_expression" => {
            let column = || {
                annotation(file, node, true)
                    .filter(|one| ["Column", "AttributeOverride"].contains(&one.name.as_str()))
            };
            return pattern_of(file, node)
                .or_else(|| column().map(Value::Annotation))
                .unwrap_or(Value::Other);
        }
        _ => {}
    }
    if node.kind() == "string_literal" {
        let is_plain = !text.starts_with("\"\"\"") && !has_variable(file, node);
        let inner = text
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'));
        return inner
            .filter(|_| is_plain)
            .and_then(unescaped)
            .map_or(Value::Other, |text| Value::Literal(Literal::Text(text)));
    }
    if ["binary_expression", "additive_expression"].contains(&node.kind()) {
        let is_sum = node
            .children(&mut node.walk())
            .any(|part| part.kind() == "+");
        let parts = children(node).into_iter().map(|part| value_of(file, part));
        return match is_sum {
            true => Value::Joined(parts.collect()),
            false => Value::Other,
        };
    }
    let (digits, sign) = match text.strip_prefix('-') {
        Some(digits) => (digits.trim(), -1),
        None => (text, 1),
    };
    if let Some(number) = whole_number(digits.trim_end_matches(['l', 'L'])) {
        return Value::Literal(Literal::Number(sign * number));
    }
    let is_name = |c: char| c.is_alphanumeric() || ['_', '.', ':', '$'].contains(&c);
    match text {
        "true" => Value::Flag(true),
        "false" => Value::Flag(false),
        _ if text.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && text.chars().all(is_name) =>
        {
            let parts = text.split(['.', ':']).filter(|part| !part.is_empty());
            Value::Name(parts.map(str::to_owned).collect())
        }
        _ => Value::Other,
    }
}

/// `Pattern.compile("a+")`, `Regex("a+")` or `"a+".toRegex()`, without flags.
fn pattern_of(file: File<'_>, node: Node<'_>) -> Option<Value> {
    let parts = children(node);
    let text = match node.child_by_field_name("object") {
        Some(object) => {
            let name = node.child_by_field_name("name")?;
            let is_pattern = file.text(object) == "Pattern" && file.text(name) == "compile";
            let list = children(*parts.last()?);
            *list.first().filter(|_| is_pattern && list.len() == 1)?
        }
        None => {
            let (called, list) = (*parts.first()?, children(*parts.get(1)?));
            match (file.text(called), &children(called)[..], &list[..]) {
                ("Regex" | "Pattern.compile", _, [only]) => *children(*only).first()?,
                (_, [text, name], []) if file.text(*name) == "toRegex" => *text,
                _ => return None,
            }
        }
    };
    Some(Value::Pattern(Box::new(value_of(file, text))))
}

/// The arguments of an annotation, a call or a value of an enum.
fn arguments(file: File<'_>, list: Node<'_>) -> Arguments {
    let of = |node: Node<'_>| match (node.kind(), &children(node)[..]) {
        ("element_value_pair", [name, value]) => {
            (file.text(*name).to_owned(), value_of(file, *value))
        }
        ("value_argument", [name, value]) => (file.text(*name).to_owned(), value_of(file, *value)),
        ("value_argument", [value]) => (String::new(), value_of(file, *value)),
        _ => (String::new(), value_of(file, node)),
    };
    children(list).into_iter().map(of).collect()
}

/// The words before a declaration, without the annotations.
pub fn modifiers(file: File<'_>, node: Node<'_>) -> Vec<String> {
    let all = children(node)
        .into_iter()
        .filter(|part| part.kind() == "modifiers");
    let words = all.flat_map(|part| {
        let parts: Vec<_> = part.children(&mut part.walk()).collect();
        parts
            .into_iter()
            .filter(|part| !part.kind().contains("annotation"))
    });
    words.map(|part| file.text(part).to_owned()).collect()
}

fn annotations(file: File<'_>, node: Node<'_>, is_for_field: bool) -> Vec<Annotation> {
    let all = children(node)
        .into_iter()
        .filter(|part| part.kind() == "modifiers");
    let all = all
        .flat_map(children)
        .filter(|part| part.kind().contains("annotation"));
    all.filter_map(|one| annotation(file, one, is_for_field))
        .collect()
}

/// `@Size(max = 20)`, or `Size(max = 20)` in another annotation of Kotlin.
fn annotation(file: File<'_>, node: Node<'_>, is_for_field: bool) -> Option<Annotation> {
    let mut parts = children(node);
    let site = parts
        .first()
        .filter(|part| part.kind() == "use_site_target");
    let site = site.map(|part| file.text(*part).to_owned());
    parts.retain(|part| part.kind() != "use_site_target");
    // Kotlin has the name and the arguments one level deeper.
    if let [only] = parts[..]
        && only.kind() == "constructor_invocation"
    {
        parts = children(only);
    }
    let name = file.text(*parts.first()?).rsplit('.').next()?.to_owned();
    Some(Annotation {
        name,
        arguments: parts
            .get(1)
            .map(|list| arguments(file, *list))
            .unwrap_or_default(),
        is_for_field: site.map_or(is_for_field, |site| {
            ["field", "get", "property"].contains(&site.trim_end_matches(':'))
        }),
    })
}

/// `public String getName()`
fn getter(file: File<'_>, node: Node<'_>, annotations: Vec<Annotation>) -> Option<Member> {
    let name = node.child_by_field_name("name")?;
    let ty = file.text(node.child_by_field_name("type")?);
    let own = file.text(name);
    let own = own.strip_prefix("get").or_else(|| own.strip_prefix("is"))?;
    let has_inputs = !children(node.child_by_field_name("parameters")?).is_empty();
    let is_static = modifiers(file, node).iter().any(|word| word == "static");
    let mut chars = own.chars();
    let first = chars.next().filter(|c| c.is_uppercase())?;
    if has_inputs || is_static || ty == "void" {
        return None;
    }
    // Java leaves `getURL` as `URL`.
    let own = match chars.clone().next().is_some_and(char::is_uppercase) {
        true => own.to_owned(),
        false => first.to_lowercase().chain(chars).collect(),
    };
    Some(Member {
        name: own,
        place: file.place(name),
        ty: ty_of(ty),
        annotations,
        call: None,
    })
}

/// A parameter of a constructor in Kotlin. With `val` or `var` it is a field too.
fn parameter(file: File<'_>, node: Node<'_>, class: &mut Class) {
    let parts = children(node);
    let Some(at) = parts.iter().position(|part| part.kind() == "identifier") else {
        return;
    };
    let Some(name) = parts.get(at) else {
        return;
    };
    let own = file.text(*name).to_owned();
    class.parameters.push(own.clone());
    let is_field = node
        .children(&mut node.walk())
        .any(|part| ["val", "var"].contains(&part.kind()));
    if is_field {
        class.members.push(Member {
            name: own,
            place: file.place(*name),
            ty: parts.get(at + 1).and_then(|ty| ty_of(file.text(*ty))),
            annotations: annotations(file, node, false),
            call: None,
        });
    }
}

fn entry(file: File<'_>, node: Node<'_>) -> Option<Entry> {
    let parts = children(node);
    let name = parts.iter().find(|part| part.kind() == "identifier")?;
    let list = parts
        .iter()
        .find(|part| ["argument_list", "value_arguments"].contains(&part.kind()));
    Some(Entry {
        name: file.text(*name).trim_matches('`').to_owned(),
        annotations: annotations(file, node, true),
        arguments: list.map(|list| arguments(file, *list)).unwrap_or_default(),
    })
}

/// `extends Base<String>`, or `: Base<String>()` in Kotlin.
fn extended(file: File<'_>, node: Node<'_>, parts: &[Node<'_>]) -> Option<Ty> {
    if let Some(base) = node.child_by_field_name("superclass") {
        return ty_of(file.text(*children(base).first()?));
    }
    let lists = parts
        .iter()
        .filter(|part| part.kind() == "delegation_specifiers");
    let mut bases = lists.flat_map(|list| children(*list)).flat_map(children);
    let base = bases.find(|base| base.kind() == "constructor_invocation")?;
    ty_of(file.text(*children(base).first()?))
}

/// What an object gives to its base class, if that is a table of Exposed.
fn table_base(file: File<'_>, parts: &[Node<'_>]) -> Option<Arguments> {
    let lists = parts
        .iter()
        .filter(|part| part.kind() == "delegation_specifiers");
    let bases = lists.flat_map(|list| children(*list)).flat_map(children);
    bases.into_iter().find_map(|base| {
        let parts = children(base);
        let name = file.text(*parts.first()?).split('<').next()?;
        let is_table = base.kind() == "constructor_invocation" && name.ends_with("Table");
        is_table.then(|| {
            parts
                .get(1)
                .map(|list| arguments(file, *list))
                .unwrap_or_default()
        })
    })
}

/// The first call in `varchar("name", 10).nullable()`, and the names of the others.
fn call_of(file: File<'_>, node: Node<'_>) -> Option<Call> {
    let mut then = Vec::new();
    let mut node = node;
    loop {
        let parts = children(node);
        let (kind, first) = (node.kind(), *parts.first()?);
        match (kind, first.kind()) {
            ("call_expression", "identifier") => {
                let find = |kind: &str| parts.iter().find(|part| part.kind() == kind);
                let of = find("type_arguments").map(|list| children(*list));
                return Some(Call {
                    name: file.text(first).to_owned(),
                    of: of.and_then(|all| ty_of(file.text(*all.first()?))),
                    arguments: arguments(file, *find("value_arguments")?),
                    then,
                });
            }
            ("navigation_expression", _) => {
                then.push(file.text(*parts.last()?).to_owned());
                node = first;
            }
            ("call_expression", _) => node = first,
            _ => return None,
        }
    }
}

/// Whether all that the grammar does not know is in the body of a function.
fn errors_are_in_code(node: Node<'_>) -> bool {
    let is_code = [
        "block",
        "constructor_body",
        "function_body",
        "getter",
        "setter",
    ];
    is_code.contains(&node.kind())
        || (!node.is_error()
            && !node.is_missing()
            && node
                .children(&mut node.walk())
                .filter(Node::has_error)
                .all(errors_are_in_code))
}
