//! Read the fields of Go structs: their types, and the names and rules in their tags.

use tree_sitter::Node;

use crate::code::{File, children, unescaped};
use crate::go::{basic, body};
use crate::report::{Place, Unreadable};
use crate::rust::{Column, Embed, Holds, Reading};
use crate::stored::{Basic, Native};

#[derive(Debug, Clone)]
pub(super) struct Struct {
    pub(super) name: String,
    pub(super) place: Place,
    pub(super) table: Option<String>,
    pub(super) columns: Vec<Column>,
    pub(super) embeds: Vec<Embed>,
    pub(super) covers: Vec<String>,
    /// The fields of embedded types that have the name of a column.
    pub(super) unnamed: Vec<String>,
    /// The fields with a rule in a tag, as types of their own.
    pub(super) ruled: Vec<(Column, Result<Reading, Unreadable>)>,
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

/// The paths of the packages, with the names that the file gives them.
pub(super) type Imports = Vec<(Option<String>, String)>;

pub(super) fn imports(file: File<'_>, root: Node<'_>) -> Imports {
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

/// The path of a package. Nothing if its name is not the last part of a path.
fn import_of<'b>(imports: &'b Imports, package: &str) -> &'b str {
    let is_meant = |(name, path): &&(Option<String>, String)| match name {
        Some(name) => name == package,
        None => path.rsplit('/').next() == Some(package),
    };
    let path = imports.iter().find(is_meant);
    path.map_or("", |(_, path)| path)
}

/// The table that a tag names, and the columns.
pub(super) fn fields(
    file: File<'_>,
    imports: &Imports,
    (owner, place): (String, Place),
    node: Node<'_>,
) -> Struct {
    let mut table = None;
    let (mut columns, mut ruled) = (Vec::new(), Vec::new());
    let (mut embeds, mut covers, mut unnamed) = (Vec::new(), Vec::new(), Vec::new());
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
        let mut names: Vec<_> = field
            .children_by_field_name("name", &mut field.walk())
            .collect();
        if explicit == Some("-") {
            covers.extend(names.iter().map(|name| file.text(*name).to_owned()));
            continue;
        }
        if let Some(embed) = embedded(file, imports, (field, ty), (tag, explicit)) {
            embeds.push(embed);
            continue;
        }
        // `Status `db:"status"`` has the name of its type, and can be a struct for several columns.
        let is_unnamed = names.is_empty();
        if is_unnamed {
            names.push(ty);
        }
        for name in names {
            let own = file.text(name);
            let own = own.rsplit(['.', '*']).next().unwrap_or(own);
            let mut column = Column {
                field: format!("{owner}.{own}"),
                name: explicit.unwrap_or(own).to_owned(),
                is_explicit: explicit.is_some(),
                place: file.place(name),
                holds: holds(file, imports, ty),
                native: Native::default(),
            };
            column.native = native(tag, file.text(ty), &column);
            if is_unnamed {
                column.native.is_column = false;
                unnamed.push(column.field.clone());
            }
            // The star of `*Status` is not in its type.
            if file.text(field).starts_with('*') {
                column.native.takes_null = Some(true);
            }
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
        embeds,
        covers,
        unnamed,
        ruled,
    }
}

/// `Audit` or `*models.Audit` without a name, and a field that GORM or Bun spreads out.
fn embedded(
    file: File<'_>,
    imports: &Imports,
    (field, ty): (Node<'_>, Node<'_>),
    (tag, explicit): (&str, Option<&str>),
) -> Option<Embed> {
    let gorm = option(tag, "gorm").unwrap_or_default();
    let gorm = |wanted: &str| {
        let mut parts = gorm
            .split(';')
            .map(|part| part.split_once(':').unwrap_or((part, "")));
        let part = parts.find(|(key, _)| key.trim().eq_ignore_ascii_case(wanted));
        part.map(|(_, value)| value)
    };
    let bun = option(tag, "bun").and_then(|tag| tag.strip_prefix("embed:"));
    let is_named = field.child_by_field_name("name").is_some();
    // sqlx reads `Audit `db:"audit"`` from columns such as `audit.name`.
    let is_embedded = !is_named && explicit.is_none();
    if !is_embedded && gorm("embedded").is_none() && bun.is_none() {
        return None;
    }
    let is_pointer = ty.kind() == "pointer_type" || file.text(field).starts_with('*');
    let text = file.text(ty).trim_start_matches('*');
    let (package, name) = match text.split_once('.') {
        Some((package, name)) => (Some(import_of(imports, package).to_owned()), name),
        None => (None, text),
    };
    // GORM gives `->` to all fields inside, so the linter does not follow it.
    let package = match is_only_read(tag) {
        true => Some(String::new()),
        false => package,
    };
    Some(Embed {
        name: name.to_owned(),
        package,
        prefix: bun
            .or_else(|| gorm("embeddedPrefix"))
            .unwrap_or_default()
            .to_owned(),
        is_optional: is_pointer,
    })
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
        longest: None,
        takes_null: match (inner.len() < ty.len(), is_filled) {
            (true, _) => Some(true),
            (_, true) if option(tag, "db").is_some() => Some(false),
            _ => None,
        },
        basic,
        is_column: column.is_explicit && !is_only_read(tag),
        is_written: ["gorm", "bun", "pg"]
            .iter()
            .any(|key| option(tag, key).is_some_and(|tag| !["-", "-:all"].contains(&tag))),
    }
}

/// `bun:"total,scanonly"` and `gorm:"->"` are for what a query computes.
fn is_only_read(tag: &str) -> bool {
    let has = |key, separator, wanted: &[&str]| {
        let all = option(tag, key).unwrap_or_default();
        all.split(separator).any(|one| wanted.contains(&one.trim()))
    };
    has("bun", ',', &["scanonly"])
        || has("gorm", ';', &["->", "->:true", "<-:false", "-:migration"])
}

/// `db` is for sqlx, scany and pgx.
fn column_name(tag: &str) -> Option<&str> {
    let gorm = option(tag, "gorm").and_then(|tag| {
        if ["-", "-:all"].contains(&tag) {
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
