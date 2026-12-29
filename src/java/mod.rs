//! Read Java and Kotlin: enums, the fields of JPA entities and other rows, and tables of Exposed.

mod body;
mod columns;
mod declarations;
mod model;
mod rules;
mod tree;

use std::collections::{BTreeMap, BTreeSet};

use crate::Values;
use crate::code::{Literal, values_of};
use crate::java::columns::Names;
use crate::java::model::{Annotation, Class, Entry, Shape, Value, basic, by_name, by_number};
use crate::report::Finding;
use crate::rust::{Definition, Reading, RustType};
use crate::values::amount::Amounts;
use crate::values::checks;
use crate::values::rule::Rule;

pub use crate::java::tree::{grammar, has_variable};

#[derive(Debug, Default)]
pub struct Java {
    classes: Vec<Class>,
    /// The class and the value of each constant.
    constants: BTreeMap<String, Vec<(String, Value)>>,
    findings: Vec<Finding>,
}

impl Java {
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
            // The columns are complete, also with those of base classes.
            let (embeds, covers) = (Vec::new(), Vec::new());
            let definition = Definition::Row {
                table,
                columns,
                embeds,
                covers,
            };
            let ty = RustType::new(class.name.clone(), class.place.clone(), definition);
            found.push(ty);
        }
        (found, self.findings)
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
}
