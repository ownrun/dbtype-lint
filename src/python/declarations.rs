//! Read what a file of Python defines: imports, classes and what they assign.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::code::{File, children};
use crate::python::tree::{Attribute, Class, Expr, Import, Item, Top, expr, path_of, rename, ty};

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
