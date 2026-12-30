//! Read the syntax tree of Python: expressions, imports, classes and what they assign.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::code::{File, Literal, children, whole_number};
use crate::report::Place;

/// An expression, as far as it matters here.
#[derive(Debug, Clone)]
pub(super) enum Expr {
    Text(String),
    Number(i128),
    /// `0.5`
    Float,
    Flag(bool),
    None,
    /// `sa.String`
    Name(Vec<String>),
    Call(Call),
    /// `Mapped[Status]`
    Of(Vec<String>, Vec<Expr>),
    /// `Status | None`
    Either(Vec<Expr>),
    /// Also a tuple.
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    /// The code of a `lambda`.
    Lambda(String),
    /// `[one.value for one in Status]`: the code, and what it goes through.
    Each(String, Vec<String>),
    Other,
}

#[derive(Debug, Clone)]
pub(super) struct Call {
    pub(super) name: Vec<String>,
    /// With their names. One without a name has an empty one.
    pub(super) arguments: Vec<(String, Expr)>,
    /// `*names`
    pub(super) spread: Option<Box<Expr>>,
    /// `*names` or `**options` adds others.
    pub(super) has_more: bool,
    pub(super) place: Place,
}

impl Class {
    pub(super) const fn new(name: String, place: Place) -> Self {
        Self {
            name,
            place,
            bases: Vec::new(),
            attributes: Vec::new(),
            methods: BTreeSet::new(),
            changed: BTreeSet::new(),
            has_more: false,
            is_table: false,
        }
    }

    /// Whether it has something of this name itself.
    pub(super) fn has(&self, name: &str) -> bool {
        self.methods.contains(name) || self.attributes.iter().any(|one| one.name == name)
    }
}

impl Expr {
    /// Whether it says all values by itself. A call can do anything.
    pub(super) const fn is_plain(&self) -> bool {
        matches!(
            self,
            Self::Text(_)
                | Self::Number(_)
                | Self::Name(_)
                | Self::List(_)
                | Self::Map(_)
                | Self::Each(..)
        )
    }

    pub(super) fn literal(&self) -> Option<Literal> {
        match self {
            Self::Text(text) => Some(Literal::Text(text.clone())),
            Self::Number(number) => Some(Literal::Number(*number)),
            _ => None,
        }
    }

    /// 20 in `String(20)`.
    pub(super) fn length(&self) -> Option<usize> {
        match self {
            Self::Number(length) => usize::try_from(*length).ok(),
            _ => None,
        }
    }
}

impl Call {
    pub(super) fn last(&self) -> &str {
        self.name.last().map_or("", String::as_str)
    }

    pub(super) fn named(&self, name: &str) -> Option<&Expr> {
        let mut all = self.arguments.iter();
        all.find(|(own, _)| own == name).map(|(_, value)| value)
    }

    pub(super) fn placed(&self) -> impl Iterator<Item = &Expr> {
        let all = self.arguments.iter();
        all.filter(|(name, _)| name.is_empty())
            .map(|(_, value)| value)
    }
}

/// `name: ty = value` in a class. Also a method with `@declared_attr`, by what it returns.
#[derive(Debug)]
pub(super) struct Attribute {
    pub(super) name: String,
    pub(super) place: Place,
    pub(super) ty: Option<Expr>,
    pub(super) value: Option<Expr>,
    /// The method makes a new one for each class below.
    pub(super) is_declared: bool,
}

#[derive(Debug)]
pub(super) struct Class {
    /// With the outer classes: `Order.Status`.
    pub(super) name: String,
    pub(super) place: Place,
    pub(super) bases: Vec<Expr>,
    pub(super) attributes: Vec<Attribute>,
    pub(super) methods: BTreeSet<String>,
    /// Names that code such as `if` sets, changes or removes.
    pub(super) changed: BTreeSet<String>,
    /// It has code such as `if`, which can add other attributes.
    pub(super) has_more: bool,
    /// `class Order(SQLModel, table=True)`
    pub(super) is_table: bool,
}

#[derive(Debug)]
pub(super) enum Item {
    Class(Class),
    Value(Expr, Place),
    Function,
}

/// `from .models import Status`, or `import models` without a name.
#[derive(Debug, Clone)]
pub(super) struct Import {
    /// How many dots it starts with.
    pub(super) level: usize,
    pub(super) module: Vec<String>,
    pub(super) name: Option<String>,
}

/// What a file defines at its top.
#[derive(Debug, Default)]
pub(super) struct Top {
    pub(super) items: Vec<(String, Item)>,
    /// The names that the file gives to them.
    pub(super) imports: Vec<(String, Import)>,
    /// `from .models import *`
    pub(super) stars: Vec<Import>,
    /// Names that other code than an assignment sets or changes.
    pub(super) changed: BTreeSet<String>,
}

fn path_of(text: &str) -> Option<Vec<String>> {
    let is_name =
        |part: &str| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_');
    let parts: Vec<_> = text.split('.').map(str::trim).collect();
    let is_path = parts.iter().all(|part| is_name(part));
    is_path.then(|| parts.into_iter().map(str::to_owned).collect())
}

/// Put what a name stands for in its place.
fn rename(expr: &mut Expr, names: &BTreeMap<String, Expr>) {
    let path = |name: &mut Vec<String>| {
        if let Some(Expr::Name(new)) = name.first().and_then(|first| names.get(first)) {
            name.splice(..1, new.iter().cloned());
        }
    };
    match expr {
        Expr::Name(name) => match name.first().and_then(|first| names.get(first)) {
            Some(Expr::Name(_)) => path(name),
            Some(value) if name.len() == 1 => *expr = value.clone(),
            _ => {}
        },
        Expr::Call(call) => {
            path(&mut call.name);
            let all = call.arguments.iter_mut().map(|(_, value)| value);
            all.chain(call.spread.as_deref_mut())
                .for_each(|one| rename(one, names));
        }
        Expr::Of(name, all) => {
            path(name);
            all.iter_mut().for_each(|one| rename(one, names));
        }
        Expr::Either(all) | Expr::List(all) => all.iter_mut().for_each(|one| rename(one, names)),
        Expr::Map(all) => all.iter_mut().for_each(|(key, value)| {
            rename(key, names);
            rename(value, names);
        }),
        Expr::Each(_, from) => path(from),
        Expr::Text(_)
        | Expr::Number(_)
        | Expr::Float
        | Expr::Flag(_)
        | Expr::None
        | Expr::Lambda(_)
        | Expr::Other => {}
    }
}

impl Top {
    /// Give the names from these libraries their whole path, also if the import renames them:
    /// `from enum import Enum as PyEnum`.
    pub(super) fn name_libraries(&mut self) {
        const KNOWN: &[&str] = &[
            "enum",
            "strenum",
            "backports",
            "typing",
            "typing_extensions",
            "sqlalchemy",
            "sqlmodel",
            "pydantic",
            "django",
        ];
        let is_own = |name: &str| self.items.iter().any(|(own, _)| own == name);
        let imports = self.imports.iter().filter(|(own, import)| {
            let first = import.module.first().map_or("", String::as_str);
            import.level == 0 && KNOWN.contains(&first) && !is_own(own)
        });
        let names: BTreeMap<_, _> = imports
            .map(|(own, import)| {
                let path = import.module.iter().chain(&import.name).cloned();
                (own.clone(), Expr::Name(path.collect()))
            })
            .collect();
        for (_, item) in &mut self.items {
            match item {
                Item::Class(class) => {
                    let all = class.attributes.iter_mut();
                    let all = all.flat_map(|one| one.ty.iter_mut().chain(&mut one.value));
                    all.chain(&mut class.bases)
                        .for_each(|one| rename(one, &names));
                }
                Item::Value(value, _) => rename(value, &names),
                Item::Function => {}
            }
        }
    }
}

/// The parts of a literal: whether it is raw or has parts to fill in, and its own text.
pub fn literal<'a>(file: File<'a>, node: Node<'_>) -> Option<(String, &'a str, usize)> {
    let all = children(node);
    let (first, last) = (all.first()?, all.last()?);
    let is_whole = first.kind() == "string_start" && last.kind() == "string_end";
    let start = file.text(*first);
    let inner = file.text.get(first.end_byte()..last.start_byte())?;
    let prefix = start.trim_end_matches(['"', '\'']).to_lowercase();
    is_whole.then_some((prefix, inner, start.len()))
}

/// The text of a literal. Python keeps a `\` that starts no escape.
pub fn unescaped(text: &str) -> Option<String> {
    let mut found = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            found.push(c);
            continue;
        }
        match chars.next()? {
            'n' => found.push('\n'),
            't' => found.push('\t'),
            'r' => found.push('\r'),
            c @ ('\\' | '"' | '\'') => found.push(c),
            '\n' => {}
            'x' | 'u' | 'U' | 'N' | 'a' | 'b' | 'f' | 'v' | '\r' | '0'..='7' => return None,
            c => found.extend(['\\', c]),
        }
    }
    Some(found)
}

/// Whether nothing in it was in another encoding than UTF-8.
pub fn is_known(text: &str) -> bool {
    !text.contains(char::REPLACEMENT_CHARACTER)
}

fn text_of(file: File<'_>, node: Node<'_>) -> Option<String> {
    if node.kind() == "concatenated_string" {
        return children(node)
            .into_iter()
            .map(|one| text_of(file, one))
            .collect();
    }
    let (prefix, inner, _) = literal(file, node).filter(|(_, inner, _)| is_known(inner))?;
    match prefix.as_str() {
        "" | "u" => unescaped(inner),
        "r" => Some(inner.to_owned()),
        _ => None,
    }
}

pub(super) fn expr(file: File<'_>, node: Node<'_>) -> Expr {
    let all = |node: Node<'_>| -> Vec<Expr> {
        let all = children(node).into_iter();
        all.map(|one| expr(file, one)).collect()
    };
    let field = |name: &str| node.child_by_field_name(name);
    let path = |node: Node<'_>| path_of(file.text(node));
    match node.kind() {
        "string" | "concatenated_string" => text_of(file, node).map_or(Expr::Other, Expr::Text),
        "integer" => whole_number(file.text(node)).map_or(Expr::Other, Expr::Number),
        "float" => Expr::Float,
        "true" => Expr::Flag(true),
        "false" => Expr::Flag(false),
        "none" => Expr::None,
        "identifier" | "attribute" => path(node).map_or(Expr::Other, Expr::Name),
        // `NEW = "new", "New"` has no brackets.
        "list" | "tuple" | "set" | "expression_list" => Expr::List(all(node)),
        "dictionary" => {
            let all = children(node).into_iter();
            let all = all.map(|one| {
                let side = |name: &str| one.child_by_field_name(name);
                let side = |name: &str| side(name).map_or(Expr::Other, |one| expr(file, one));
                (side("key"), side("value"))
            });
            Expr::Map(all.collect())
        }
        "lambda" => Expr::Lambda(file.text(node).to_owned()),
        "list_comprehension" => {
            let each = children(node).into_iter();
            let each = each.filter(|one| one.kind() == "for_in_clause");
            let from: Vec<_> = each
                .filter_map(|one| path(one.child_by_field_name("right")?))
                .collect();
            match <[Vec<String>; 1]>::try_from(from) {
                Ok([from]) => Expr::Each(file.text(node).to_owned(), from),
                Err(_) => Expr::Other,
            }
        }
        "type" | "parenthesized_expression" => {
            let inner = children(node);
            inner.first().map_or(Expr::Other, |one| expr(file, *one))
        }
        "unary_operator" => match field("argument").map(|one| expr(file, one)) {
            Some(Expr::Number(number)) if file.text(node).starts_with('-') => Expr::Number(-number),
            Some(Expr::Float) => Expr::Float,
            _ => Expr::Other,
        },
        "union_type" => either(all(node)),
        "binary_operator" => {
            let is_union = field("operator").is_some_and(|one| one.kind() == "|");
            let sides = ["left", "right"].into_iter().filter_map(field);
            match is_union {
                true => either(sides.map(|one| expr(file, one)).collect()),
                false => Expr::Other,
            }
        }
        "generic_type" => match children(node)[..] {
            [name, list] => path(name).map_or(Expr::Other, |name| Expr::Of(name, all(list))),
            _ => Expr::Other,
        },
        "subscript" => {
            let mut walk = node.walk();
            let inner = node.children_by_field_name("subscript", &mut walk);
            let inner: Vec<_> = inner.map(|one| expr(file, one)).collect();
            // `Literal["a", "b"]`, also with a tuple.
            let inner = match <[Expr; 1]>::try_from(inner) {
                Ok([Expr::List(all)]) => all,
                Ok([only]) => vec![only],
                Err(all) => all,
            };
            let name = field("value").and_then(path);
            name.map_or(Expr::Other, |name| Expr::Of(name, inner))
        }
        "call" => match (field("function").and_then(path), field("arguments")) {
            (Some(name), Some(list)) if list.kind() == "argument_list" => {
                Expr::Call(call(file, node, name, list))
            }
            // `Enum(Status).with_variant(...)`: what the other databases get is not known here.
            (None, Some(_)) => {
                let method = field("function");
                let inner = method.and_then(|one| one.child_by_field_name("object"));
                match inner.map(|one| expr(file, one)) {
                    Some(inner @ Expr::Call(_)) if file.text(node).contains("with_variant") => {
                        Expr::Call(Call {
                            name: vec!["with_variant".to_owned()],
                            arguments: vec![(String::new(), inner)],
                            spread: None,
                            has_more: false,
                            place: file.place(node),
                        })
                    }
                    _ => Expr::Other,
                }
            }
            _ => Expr::Other,
        },
        _ => Expr::Other,
    }
}

fn either(all: Vec<Expr>) -> Expr {
    let all = all.into_iter().flat_map(|one| match one {
        Expr::Either(inner) => inner,
        one => vec![one],
    });
    Expr::Either(all.collect())
}

fn call(file: File<'_>, node: Node<'_>, name: Vec<String>, list: Node<'_>) -> Call {
    let (mut arguments, mut spread, mut has_more) = (Vec::new(), None, false);
    for one in children(list) {
        let (name, value) = (one.child_by_field_name("name"), "value");
        match (one.kind(), name, one.child_by_field_name(value)) {
            ("list_splat" | "dictionary_splat", ..) => {
                has_more = true;
                let inner = children(one).first().map(|one| expr(file, *one));
                spread = inner.filter(|_| one.kind() == "list_splat").map(Box::new);
            }
            ("keyword_argument", Some(name), Some(value)) => {
                arguments.push((file.text(name).to_owned(), expr(file, value)));
            }
            _ => arguments.push((String::new(), expr(file, one))),
        }
    }
    Call {
        name,
        arguments,
        spread,
        has_more,
        place: file.place(node),
    }
}

/// A type. It can be a text: `Mapped["Status | None"]`.
fn ty(file: File<'_>, node: Node<'_>) -> Expr {
    unquoted(file, expr(file, node))
}

fn unquoted(file: File<'_>, ty: Expr) -> Expr {
    let each = |all: Vec<Expr>| all.into_iter().map(|one| unquoted(file, one)).collect();
    match ty {
        Expr::Text(text) => {
            let inner = File {
                path: file.path,
                text: &text,
            };
            let tree = inner.parse(&tree_sitter_python::LANGUAGE.into());
            let found = tree.and_then(|tree| {
                let statement = children(tree.root_node()).first().copied()?;
                let value = children(statement).first().copied()?;
                Some(expr(inner, value))
            });
            // A text in a text is no type.
            match found {
                Some(Expr::Text(_)) | None => Expr::Other,
                Some(found) => found,
            }
        }
        Expr::Of(name, all) if name.last().is_none_or(|last| last != "Literal") => {
            Expr::Of(name, each(all))
        }
        Expr::Either(all) => Expr::Either(each(all)),
        ty => ty,
    }
}

/// What a file defines, also inside of `if` and `try`.
pub(super) fn top(file: File<'_>, node: Node<'_>, found: &mut Top) {
    for one in children(node) {
        match one.kind() {
            "class_definition" => classes(file, one, None, found),
            "function_definition" => {
                if let Some(name) = one.child_by_field_name("name") {
                    let name = file.text(name).to_owned();
                    found.items.push((name, Item::Function));
                }
            }
            "decorated_definition" => {
                if let Some(inner) = one.child_by_field_name("definition") {
                    match inner.kind() {
                        "class_definition" => classes(file, inner, None, found),
                        _ => {
                            let name = inner.child_by_field_name("name");
                            let name = name.map(|name| file.text(name).to_owned());
                            found.items.extend(name.map(|name| (name, Item::Function)));
                        }
                    }
                }
            }
            "import_statement" | "import_from_statement" => imports(file, one, found),
            "type_alias_statement" => {
                let sides = ["left", "right"].map(|side| one.child_by_field_name(side));
                if let [Some(name), Some(value)] = sides {
                    let value = Item::Value(ty(file, value), file.place(name));
                    found.items.push((file.text(name).to_owned(), value));
                }
            }
            "expression_statement" => {
                match attribute(file, one) {
                    Some(attribute) => found.items.extend(
                        attribute
                            .value
                            .map(|value| (attribute.name, Item::Value(value, attribute.place))),
                    ),
                    None => changes(file, one, &mut found.changed),
                }
                // `NAMES += ["new"]`
                if let Some(change) = children(one).first()
                    && change.kind() == "augmented_assignment"
                    && let Some(name) = change.child_by_field_name("left")
                {
                    let value = Item::Value(Expr::Other, file.place(name));
                    found.items.push((file.text(name).to_owned(), value));
                }
            }
            "if_statement" | "try_statement" | "else_clause" | "elif_clause" | "except_clause"
            | "finally_clause" | "with_statement" | "block" => top(file, one, found),
            _ => changes(file, one, &mut found.changed),
        }
    }
}

fn imports(file: File<'_>, node: Node<'_>, found: &mut Top) {
    let dotted = |node: Node<'_>| path_of(file.text(node)).unwrap_or_default();
    let from = node.child_by_field_name("module_name");
    let (level, module) = match from {
        Some(from) if from.kind() == "relative_import" => {
            let text = file.text(from);
            let rest = text.trim_start_matches('.');
            (text.len() - rest.len(), path_of(rest).unwrap_or_default())
        }
        Some(from) => (0, dotted(from)),
        None => (0, Vec::new()),
    };
    if children(node)
        .iter()
        .any(|one| one.kind() == "wildcard_import")
    {
        return found.stars.push(Import {
            level,
            module,
            name: None,
        });
    }
    for one in node.children_by_field_name("name", &mut node.walk()) {
        let alias = one.child_by_field_name("alias");
        let name = one.child_by_field_name("name").unwrap_or(one);
        let path = dotted(name);
        let Some(last) = path.last().cloned() else {
            continue;
        };
        let (own, import) = match from {
            Some(_) => (last.clone(), (level, module.clone(), Some(last))),
            // `import app.models` gives the name `app`.
            None if alias.is_none() => (path[0].clone(), (0, vec![path[0].clone()], None)),
            None => (last, (0, path, None)),
        };
        let own = alias.map_or(own, |alias| file.text(alias).to_owned());
        let (level, module, name) = import;
        found.imports.push((
            own,
            Import {
                level,
                module,
                name,
            },
        ));
    }
}

/// `name: ty = value`, with one name on the left.
fn attribute(file: File<'_>, statement: Node<'_>) -> Option<Attribute> {
    let node = *children(statement).first()?;
    let name = node.child_by_field_name("left")?;
    if node.kind() != "assignment" || name.kind() != "identifier" {
        return None;
    }
    let of = node.child_by_field_name("type").map(|one| ty(file, one));
    let value = node.child_by_field_name("right").map(|one| expr(file, one));
    Some(Attribute {
        name: file.text(name).to_owned(),
        place: file.place(name),
        ty: of,
        value,
        is_declared: false,
    })
}

/// What `@declared_attr def status(cls) -> Mapped[Status]: return mapped_column()` declares.
fn declared(file: File<'_>, node: Node<'_>) -> Option<Attribute> {
    let mut marks = children(node).into_iter();
    let is_declared = marks.any(|one| {
        one.kind() == "decorator" && {
            let name = file.text(one).trim_start_matches('@').trim();
            name.split('.').any(|part| part == "declared_attr")
        }
    });
    let function = node.child_by_field_name("definition")?;
    let name = function.child_by_field_name("name")?;
    if !is_declared || function.kind() != "function_definition" {
        return None;
    }
    let body = children(function.child_by_field_name("body")?);
    let value = body.last().filter(|one| one.kind() == "return_statement");
    // Any other step before it can decide what comes back.
    let is_text = |one: &Node<'_>| {
        let inner = children(*one);
        one.kind() == "expression_statement" && inner.iter().all(|one| one.kind() == "string")
    };
    let is_only = body.iter().rev().skip(1).all(is_text);
    let value = value.filter(|_| is_only);
    let value = value.and_then(|one| children(*one).first().map(|one| expr(file, *one)));
    Some(Attribute {
        name: file.text(name).to_owned(),
        place: file.place(name),
        ty: function
            .child_by_field_name("return_type")
            .map(|one| ty(file, one)),
        value: Some(value.unwrap_or(Expr::Other)),
        is_declared: true,
    })
}

/// The names that a target of an assignment is about: `LABELS[NEW]` changes `LABELS`, and not `NEW`.
fn targets(file: File<'_>, node: Node<'_>, found: &mut BTreeSet<String>) {
    let inner = match node.kind() {
        "identifier" => {
            found.insert(file.text(node).to_owned());
            return;
        }
        "subscript" => "value",
        "attribute" => "object",
        "call" => "function",
        "pattern_list" | "tuple_pattern" | "list_pattern" | "expression_list" | "tuple"
        | "list" => {
            return children(node)
                .into_iter()
                .for_each(|one| targets(file, one, found));
        }
        _ => return,
    };
    if let Some(inner) = node.child_by_field_name(inner) {
        targets(file, inner, found);
    }
}

/// The names that code sets, removes or adds something to, such as `STATES.append("new")`.
fn changes(file: File<'_>, node: Node<'_>, found: &mut BTreeSet<String>) {
    const METHODS: &[&str] = &[
        "append",
        "clear",
        "extend",
        "insert",
        "pop",
        "remove",
        "setdefault",
        "update",
    ];
    match node.kind() {
        "function_definition" | "class_definition" | "lambda" => return,
        "assignment" | "augmented_assignment" | "for_statement" => {
            if let Some(left) = node.child_by_field_name("left") {
                targets(file, left, found);
            }
        }
        "delete_statement" => children(node)
            .into_iter()
            .for_each(|one| targets(file, one, found)),
        "call" => {
            if let Some(function) = node.child_by_field_name("function")
                && let Some(method) = function.child_by_field_name("attribute")
                && let Some(object) = function.child_by_field_name("object")
                && METHODS.contains(&file.text(method))
            {
                targets(file, object, found);
            }
        }
        _ => {}
    }
    children(node)
        .into_iter()
        .for_each(|one| changes(file, one, found));
}

fn classes(file: File<'_>, node: Node<'_>, outer: Option<&str>, found: &mut Top) {
    let (Some(name), Some(body)) = (
        node.child_by_field_name("name"),
        node.child_by_field_name("body"),
    ) else {
        return;
    };
    let own = file.text(name);
    let full = outer.map_or_else(|| own.to_owned(), |outer| format!("{outer}.{own}"));
    let mut class = Class::new(full, file.place(name));
    for one in children(body) {
        let is_read = match one.kind() {
            "class_definition" | "function_definition" | "decorated_definition" => true,
            "expression_statement" => attribute(file, one).is_some(),
            _ => false,
        };
        if !is_read {
            changes(file, one, &mut class.changed);
        }
    }
    let bases = node.child_by_field_name("superclasses");
    let bases = bases.map(children).unwrap_or_default().into_iter();
    let (options, bases): (Vec<_>, Vec<_>) =
        bases.partition(|one| one.kind() == "keyword_argument");
    let is_table = |one: &Node<'_>| {
        let side = |name: &str| one.child_by_field_name(name).map(|one| file.text(one));
        side("name") == Some("table") && side("value") == Some("True")
    };
    class.is_table = options.iter().any(is_table);
    let bases = bases.into_iter();
    class.bases = bases.map(|one| expr(file, one)).collect();
    // Names that the body of the class defines come before those of the file.
    let nested = children(body).into_iter().filter_map(|one| {
        let inner = one.child_by_field_name("definition").unwrap_or(one);
        let name = inner.child_by_field_name("name")?;
        (inner.kind() == "class_definition").then(|| file.text(name))
    });
    let path = |inner: &str| {
        let outer = class.name.split('.').chain([inner]);
        Expr::Name(outer.map(str::to_owned).collect())
    };
    let mut names: BTreeMap<_, _> = nested.map(|one| (one.to_owned(), path(one))).collect();
    for one in children(body) {
        match one.kind() {
            "class_definition" => classes(file, one, Some(&class.name), found),
            "function_definition" => {
                let name = one.child_by_field_name("name");
                class
                    .methods
                    .extend(name.map(|name| file.text(name).to_owned()));
            }
            "decorated_definition" => {
                let inner = one.child_by_field_name("definition");
                let name = inner.and_then(|inner| inner.child_by_field_name("name"));
                match (inner, declared(file, one)) {
                    // The code in a method does not see the names of the class.
                    (_, Some(mut attribute)) => {
                        attribute.ty.iter_mut().for_each(|ty| rename(ty, &names));
                        class.attributes.push(attribute);
                    }
                    (Some(inner), _) if inner.kind() == "class_definition" => {
                        classes(file, inner, Some(&class.name), found);
                    }
                    _ => class
                        .methods
                        .extend(name.map(|name| file.text(name).to_owned())),
                }
            }
            "expression_statement" => match attribute(file, one) {
                Some(mut attribute) => {
                    attribute.ty.iter_mut().for_each(|ty| rename(ty, &names));
                    if class.changed.contains(&attribute.name)
                        && let Some(value) = &mut attribute.value
                        && value.is_plain()
                    {
                        *value = Expr::Other;
                    }
                    match &mut attribute.value {
                        // It can be the second name of a member.
                        None | Some(Expr::Name(_)) => {}
                        Some(value) => {
                            rename(value, &names);
                            if matches!(
                                value,
                                Expr::Text(_) | Expr::Number(_) | Expr::List(_) | Expr::Of(..)
                            ) {
                                names.insert(attribute.name.clone(), value.clone());
                            } else if let Some(old) = names.get_mut(&attribute.name) {
                                *old = Expr::Other;
                            }
                        }
                    }
                    // The last value counts.
                    if attribute.value.is_some() {
                        let is_old =
                            |one: &Attribute| one.name == attribute.name && one.value.is_some();
                        class.attributes.retain(|one| !is_old(one));
                    }
                    class.attributes.push(attribute);
                }
                None => {
                    let inner = children(one);
                    class.has_more |= inner
                        .iter()
                        .any(|one| !["string", "ellipsis"].contains(&one.kind()));
                }
            },
            "pass_statement" => {}
            _ => class.has_more = true,
        }
    }
    found.items.push((class.name.clone(), Item::Class(class)));
}
