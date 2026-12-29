//! Read the fields of a `z.object`.

use std::cell::Cell;
use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Source, children};
use crate::report::Place;
use crate::rust::{Column, Definition, Holds, RustType};
use crate::stored::Native;
use crate::typescript::body::{Body, find};
use crate::typescript::finish::own_type;
use crate::typescript::shape::{Shape, listed_shape, texts};
use crate::typescript::value::{Value, key, value_of};
use crate::typescript::{TypeScript, part};

impl<'a> TypeScript<'a> {
    /// `const userSchema = z.object({ ... })` without a type, as if its type was called `user`.
    pub(super) fn add_schemas(&self, found: &mut Vec<RustType>) {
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

    /// `type Order = z.infer<typeof orderSchema>`, with a `z.object` in the constant.
    pub(super) fn object_row(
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
        let (embeds, covers) = (Vec::new(), Vec::new());
        Some((
            place,
            Definition::Row {
                table,
                columns,
                embeds,
                covers,
            },
        ))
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
