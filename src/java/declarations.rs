//! Read the declarations in a file of Java or Kotlin: classes, their members and constants.

use std::path::Path;
use std::sync::Arc;

use tree_sitter::Node;

use crate::code::{File, Language, children};
use crate::java::Java;
use crate::java::model::{Annotation, Class, Member, Shape, Value};
use crate::java::tree::{
    annotations, call_of, entry, errors_are_in_code, extended, getter, grammar, is_kotlin,
    modifiers, parameter, table_base, ty_of, value_of,
};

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
}
