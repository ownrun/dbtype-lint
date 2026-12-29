//! Read the syntax tree of Java and Kotlin: values, annotations, types and parts of classes.

use std::path::Path;

use tree_sitter::Node;

use crate::code::{File, Literal, children, unescaped, whole_number};
use crate::java::model::{Annotation, Arguments, Call, Class, Entry, Member, Ty, Value};

pub fn grammar(path: &Path) -> tree_sitter::Language {
    match is_kotlin(path) {
        true => tree_sitter_kotlin_ng::LANGUAGE.into(),
        false => tree_sitter_java::LANGUAGE.into(),
    }
}

pub fn is_kotlin(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "kt")
}

/// Read `Map<String, Order.Status>?`, `byte @Size []` or `int[]`.
pub(super) fn ty_of(text: &str) -> Option<Ty> {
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

pub(super) fn annotations(file: File<'_>, node: Node<'_>, is_for_field: bool) -> Vec<Annotation> {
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
pub(super) fn getter(
    file: File<'_>,
    node: Node<'_>,
    annotations: Vec<Annotation>,
) -> Option<Member> {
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
pub(super) fn parameter(file: File<'_>, node: Node<'_>, class: &mut Class) {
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

pub(super) fn entry(file: File<'_>, node: Node<'_>) -> Option<Entry> {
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
pub(super) fn extended(file: File<'_>, node: Node<'_>, parts: &[Node<'_>]) -> Option<Ty> {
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
pub(super) fn table_base(file: File<'_>, parts: &[Node<'_>]) -> Option<Arguments> {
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
pub(super) fn call_of(file: File<'_>, node: Node<'_>) -> Option<Call> {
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
pub(super) fn errors_are_in_code(node: Node<'_>) -> bool {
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
