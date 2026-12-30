//! What a file of Python has, and how to read its expressions.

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

pub(super) fn path_of(text: &str) -> Option<Vec<String>> {
    let is_name =
        |part: &str| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_');
    let parts: Vec<_> = text.split('.').map(str::trim).collect();
    let is_path = parts.iter().all(|part| is_name(part));
    is_path.then(|| parts.into_iter().map(str::to_owned).collect())
}

/// Put what a name stands for in its place.
pub(super) fn rename(expr: &mut Expr, names: &BTreeMap<String, Expr>) {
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
pub(super) fn ty(file: File<'_>, node: Node<'_>) -> Expr {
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
