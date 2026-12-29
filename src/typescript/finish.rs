//! Make the types of all files, and tell what each field holds.

use std::collections::BTreeSet;

use crate::code::{Literal, values_of};
use crate::report::{Finding, Place, Unreadable};
use crate::rust::{Column, Definition, Holds, Reading, RustType};
use crate::stored::Basic;
use crate::typescript::resolve::Found;
use crate::typescript::{Shape, TypeScript};

const UNKNOWN: &str = "the linter does not know the type of this field";

impl<'a> TypeScript<'a> {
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
                embeds: row.bases.clone(),
                covers: row.covers.clone(),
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

    pub(super) fn holds(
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
pub(super) fn own_type(
    column: &Column,
    definition: Definition,
    types: &mut Vec<RustType>,
) -> Holds {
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
