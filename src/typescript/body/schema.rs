//! Read the checks of a zod schema.

use tree_sitter::Node;

use crate::Values;
use crate::code::Literal;
use crate::report::Unreadable;
use crate::typescript::body::{Body, Returns, arguments, cleaned};
use crate::typescript::{numbers, part, texts};
use crate::values::amount::Amounts;
use crate::values::checks::{self, Step, Test, compared_with};
use crate::values::rule::Rule;

impl<'a> Body<'a> {
    /// The steps of `slugSchema.parse(value)`.
    pub(super) fn parsed(&self, node: Node<'_>) -> Option<Result<Vec<Step>, Unreadable>> {
        let (of, method) = self.method(node)?;
        let is_parse =
            ["parse", "safeParse"].contains(&method) && self.takes_value(self.plain(node));
        if !is_parse {
            return None;
        }
        Some(self.schema(of).map(|(steps, _)| steps))
    }

    /// The checks of `z.string().min(1)`, and what it holds without them.
    pub fn schema(&self, node: Node<'_>) -> Result<(Vec<Step>, Values), Unreadable> {
        let node = self.plain(node);
        let unknown = || self.refuse(node, "cannot read this schema");
        if node.kind() == "identifier" {
            let found = self.with_constant(node, &|body, value| Some(body.schema(value)));
            return found.unwrap_or_else(|| Err(unknown()));
        }
        let function = part(node, "function").ok_or_else(unknown)?;
        // The chain can start on a new line.
        let name: String = self.file.text(function).split_whitespace().collect();
        let root = name
            .strip_prefix("z.")
            .or_else(|| name.strip_prefix("zod."));
        match root.map(|root| root.strip_prefix("coerce.").unwrap_or(root)) {
            Some("string") => return Ok((Vec::new(), texts())),
            Some("number") => return Ok((Vec::new(), numbers())),
            Some("int") => {
                self.is_whole.set(true);
                return Ok((Vec::new(), numbers()));
            }
            Some("email" | "uuid" | "url" | "cuid" | "cuid2" | "ulid" | "nanoid") => {
                return Ok((vec![Step::Must(self.unread(node))], texts()));
            }
            _ => {}
        }
        let (of, method) = self.method(node).ok_or_else(unknown)?;
        let (mut steps, base) = self.schema(of)?;
        let first = arguments(node).first().copied();
        let limit = || match self.all.constant(self.file, first?)? {
            Literal::Number(number) => Some(number),
            Literal::Text(_) => None,
        };
        let is_text = matches!(base, Values::Text(_));
        let sized = |amounts: Amounts| match is_text {
            true => Test::units(amounts, 2, self.file.place(node)),
            false => Test::number(&amounts),
        };
        let compared = |op: &str, limit: Option<i128>| Some(sized(compared_with(op, limit?)?));
        let part_of = |at_start: bool, at_end: bool| match self.all.constant(self.file, first?)? {
            Literal::Text(text) => Test::part(&text, at_start, at_end),
            Literal::Number(_) => None,
        };
        let test = match method {
            "optional" | "nullable" | "nullish" | "default" | "describe" | "brand" | "catch"
            | "readonly" | "meta" | "finite" => return Ok((steps, base)),
            "int" | "safe" => {
                self.is_whole.set(method == "int" || self.is_whole.get());
                return Ok((steps, base));
            }
            _ if is_text && arguments(node).is_empty() && cleaned(method).is_some() => {
                let rule = cleaned(method).unwrap_or_else(Rule::any);
                steps.push(Step::Clean(rule, self.file.place(node)));
                return Ok((steps, base));
            }
            "transform" | "pipe" | "or" | "and" | "overwrite" => return Err(unknown()),
            "min" | "gte" => compared(">=", limit()),
            "max" | "lte" => compared("<=", limit()),
            "gt" => compared(">", limit()),
            "lt" => compared("<", limit()),
            "length" => compared("==", limit()),
            "nonempty" => compared(">", Some(0)),
            "positive" => compared(">", Some(0)),
            "nonnegative" => compared(">=", Some(0)),
            "negative" => compared("<", Some(0)),
            "nonpositive" => compared("<=", Some(0)),
            "regex" => first.and_then(|pattern| self.pattern(pattern)),
            "startsWith" => part_of(true, false),
            "endsWith" => part_of(false, true),
            "includes" => part_of(false, false),
            "refine" => first.and_then(|check| {
                let mut inner = Self::new(self.all, self.file, (self.ty, self.base), self.is_whole);
                inner.depth = self.depth + 1;
                let steps = inner.steps(check, &Returns::Bool(None)).ok()?;
                checks::test_of(&steps, &self.file.place(check)).ok()
            }),
            _ => None,
        };
        steps.push(Step::Must(test.unwrap_or_else(|| {
            Test::Unread(Unreadable {
                what: format!("cannot read the check `{method}`"),
                place: self.file.place(part(function, "property").unwrap_or(node)),
            })
        })));
        Ok((steps, base))
    }
}
