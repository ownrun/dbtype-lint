//! What the schemas, functions and decorators of a type let through.

use std::cell::Cell;

use crate::Values;
use crate::code::{Source, children};
use crate::report::{Place, Unreadable};
use crate::rust::{Definition, Reading};
use crate::typescript::body::{Body, Returns, find};
use crate::typescript::class_validator::{self, Check};
use crate::typescript::shape::{Shape, shape_of, texts};
use crate::typescript::{FilePath, Row, TypeScript, part};
use crate::values::checks::{self, Step};

impl<'a> TypeScript<'a> {
    /// What a type can hold without its rule, and what the schema lets through.
    pub(super) fn schema(
        &self,
        name: &str,
        path: &FilePath,
    ) -> Option<(Values, Result<Reading, Unreadable>)> {
        let source = self.source(name, path)?;
        let tree = source
            .file
            .parse_part(&source.file.typescript(), source.range)?;
        let node = find(source.file, tree.root_node(), name)?;
        let value = part(node, "value")?;
        let is_whole = Cell::new(false);
        let read = |base: &Values| {
            let body = Body::new(self, source.file, (name, base), &is_whole);
            let (steps, own) = body.schema(value).ok()?;
            Some((own, body.reading(&steps, node)))
        };
        let (base, _) = read(&texts())?;
        is_whole.set(false);
        read(&base)
    }

    /// What the functions let through that make or check the type.
    fn checked(
        &self,
        ty: &str,
        base: &Values,
        path: &FilePath,
    ) -> Option<Result<Reading, Unreadable>> {
        // A type of this name in another file has functions of its own.
        let is_only = self.types.get(ty).is_none_or(|all| all.len() == 1);
        let all = self.functions.iter().flat_map(|(name, all)| {
            let is_own = move |own: &&(FilePath, (Source<'a>, Returns))| is_only || own.0 == *path;
            let all = all.iter().filter(is_own);
            all.map(move |(_, (source, returns))| (name.as_str(), *source, returns))
        });
        let all: Vec<_> = all
            .filter(|(_, _, returns)| returns.ty() == Some(ty))
            .collect();
        let is_maker = |returns: &Returns| matches!(returns, Returns::Made(_));
        let has_checks = all.iter().any(|(_, _, returns)| !is_maker(returns));
        let read = |(name, source, returns): &(&str, Source<'a>, &Returns)| {
            let tree = source
                .file
                .parse_part(&source.file.typescript(), source.range)?;
            let node = find(source.file, tree.root_node(), name)?;
            let is_whole = Cell::new(false);
            let mut body = Body::new(self, source.file, (ty, base), &is_whole);
            // One that takes something else is not about the text.
            if is_maker(returns) && !body.takes_base(node) {
                return None;
            }
            let steps = body.steps(node, returns);
            Some(steps.and_then(|steps| body.reading(&steps, node)))
        };
        let makers: Vec<_> = all
            .iter()
            .filter(|one| is_maker(one.2))
            .filter_map(read)
            .collect();
        // `parseSlug` can use `isSlug`. Without a function that makes it, every check counts.
        let found: Vec<_> = match makers.is_empty() && has_checks {
            true => all.iter().filter_map(read).collect(),
            false => makers,
        };
        let found = found.into_iter().collect::<Result<Vec<_>, _>>();
        found
            .map(|all| all.into_iter().reduce(Reading::or))
            .transpose()
    }

    /// `class Slug { private constructor(readonly value: string) {} }`
    pub(super) fn wrapper(&self, row: &Row) -> Option<Definition> {
        let source = self.classes.get(&row.name)?;
        if row.table.is_some() || *source.file.path != row.place.path {
            return None;
        }
        let tree = source
            .file
            .parse_part(&source.file.typescript(), source.range)?;
        let node = find(source.file, tree.root_node(), "constructor")?;
        let [input] = children(part(node, "parameters")?)[..] else {
            return None;
        };
        let ty = children(part(input, "type")?).first().copied()?;
        let Shape::Plain(base) = shape_of(source.file, ty) else {
            return None;
        };
        // `readonly value: string` in the brackets is a field too.
        let is_field = children(input)
            .iter()
            .any(|one| one.kind() == "accessibility_modifier")
            || source.file.text(input).starts_with("readonly ");
        if row.columns.len() + usize::from(is_field) != 1 {
            return None;
        }
        let modifiers = children(node);
        let mut modifiers = modifiers
            .iter()
            .filter(|one| one.kind() == "accessibility_modifier");
        let is_hidden = modifiers.any(|one| source.file.text(*one) != "public");
        let reading = if is_hidden {
            self.checked(&row.name, &base, source.file.path)?
        } else {
            let is_whole = Cell::new(false);
            let mut body = Body::new(self, source.file, (&row.name, &base), &is_whole);
            let steps = body.steps(node, &Returns::Asserts(row.name.clone()));
            steps.and_then(|steps| body.reading(&steps, node))
        };
        Some(Definition::Given(reading))
    }

    /// What the decorators of a field let through, if it holds a text or a number.
    pub(super) fn decorated(
        &self,
        checks: &[Check],
        shape: &Shape,
        place: &Place,
    ) -> Option<Result<Reading, Unreadable>> {
        let base = match shape {
            Shape::Plain(base) => base,
            Shape::Union(parts) => {
                let mut others = parts.iter().filter(|one| !matches!(one, Shape::Nothing));
                match (others.next(), others.next()) {
                    (Some(Shape::Plain(base)), None) => base,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let test = class_validator::test(self, checks, base)?;
        Some(checks::reading(&[Step::Must(test)], (base, base), place))
    }

    /// The rule of a type that can hold any text or number.
    pub(super) fn ruled(&self, name: &str, base: Values, place: &Place) -> Definition {
        let own = Self::one(&self.types, name, &place.path);
        if let Some((path, Shape::Inferred(schema))) = own
            && let Some((_, reading)) = self.schema(schema, path)
        {
            return Definition::Given(reading);
        }
        let checked = self.checked(name, &base, &place.path);
        checked.map_or(Definition::Free(base), Definition::Given)
    }
}
