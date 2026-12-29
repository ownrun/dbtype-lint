//! The decorators of `class-validator`, such as `@MaxLength(20)` on a field of an entity.

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, children};
use crate::report::{Place, Unreadable};
use crate::typescript::{TypeScript, Value, part, value_of};
use crate::values::amount::Amounts;
use crate::values::checks::{Test, compared_with};

/// One decorator, before the other files are read.
#[derive(Debug)]
pub struct Check {
    name: String,
    arguments: Vec<Value>,
    /// The pattern and the flags of `/^[a-z]+$/i`.
    pattern: Option<(String, String)>,
    /// `{ each: true }` and others change what is checked.
    has_options: bool,
    place: Place,
}

/// They say nothing about the values that a column with this type can have.
const NO_RULE: &[&str] = &[
    "IsString",
    "IsInt",
    "IsNumber",
    "IsOptional",
    "IsDefined",
    "IsBoolean",
    "IsDate",
    "IsObject",
    "IsArray",
    "IsInstance",
    "IsNotEmpty",
];

/// `file` has to use the package, since others have decorators of the same names.
pub fn checks(file: File<'_>, decorators: &[Node<'_>]) -> Vec<Check> {
    if !file.text.contains("class-validator") {
        return Vec::new();
    }
    let read = |node: &Node<'_>| {
        let call = children(*node).first().copied()?;
        let name = file.text(part(call, "function")?);
        let is_known = name.starts_with("Is")
            || [
                "Min",
                "Max",
                "MinLength",
                "MaxLength",
                "Length",
                "Matches",
                "Equals",
                "NotEquals",
                "Contains",
                "NotContains",
                "Transform",
                "Validate",
                "ValidateIf",
            ]
            .contains(&name);
        if !is_known {
            return None;
        }
        let arguments = children(part(call, "arguments")?);
        let first = arguments.first().filter(|one| one.kind() == "regex");
        let pattern = first.and_then(|one| {
            let flags = part(*one, "flags").map_or("", |flags| file.text(flags));
            let text = file.text(part(*one, "pattern")?);
            Some((text.to_owned(), flags.to_owned()))
        });
        let mut options = arguments.iter().filter(|one| one.kind() == "object");
        Some(Check {
            name: name.to_owned(),
            pattern,
            // `{ message: '...' }` changes nothing.
            has_options: options.any(|one| {
                let mut pairs = children(*one).into_iter();
                pairs.any(|pair| part(pair, "key").is_none_or(|key| file.text(key) != "message"))
            }),
            arguments: arguments.iter().map(|one| value_of(file, *one)).collect(),
            place: file.place(*node),
        })
    };
    decorators.iter().filter_map(read).collect()
}

/// What all of them let through. Nothing if none has a rule.
pub fn test(all: &TypeScript<'_>, checks: &[Check], base: &Values) -> Option<Test> {
    let is_rule = |one: &&Check| {
        let is_wrapper = ["Transform", "ValidateIf"].contains(&one.name.as_str());
        !NO_RULE.contains(&one.name.as_str()) && !is_wrapper
    };
    checks.iter().find(is_rule)?;
    let tests = checks.iter().map(|one| {
        let test = (!one.has_options).then(|| one.test(all, base)).flatten();
        test.unwrap_or_else(|| {
            Test::Unread(Unreadable {
                what: format!("cannot read the check `@{}`", one.name),
                place: one.place.clone(),
            })
        })
    });
    Some(tests.fold(Test::Always, Test::and))
}

impl Check {
    fn test(&self, all: &TypeScript<'_>, base: &Values) -> Option<Test> {
        let is_text = matches!(base, Values::Text(_));
        let argument = |at: usize| all.constant_of(self.arguments.get(at)?, &self.place.path);
        let number = |at: usize| match argument(at)? {
            Literal::Number(number) => Some(number),
            Literal::Text(_) => None,
        };
        let text = || match argument(0)? {
            Literal::Text(text) => Some(text),
            Literal::Number(_) => None,
        };
        let listed = || {
            let list = all.list(self.arguments.first()?, &self.place.path, 0)?;
            Test::listed(&list)
        };
        let one = || Test::listed(&[argument(0)?].into());
        let amount = |op: &str, limit: i128| {
            let amounts = compared_with(op, limit)?;
            (!is_text).then(|| Test::number(&amounts))
        };
        // The package counts characters, and an emoji once.
        let length = |op: &str, limit: i128| {
            let amounts = compared_with(op, limit)?;
            is_text.then(|| Test::length(&amounts))
        };
        match self.name.as_str() {
            "IsNotEmpty" if is_text => Some(Test::length(&Amounts::except(0))),
            name if NO_RULE.contains(&name) => Some(Test::Always),
            "IsIn" | "IsEnum" => listed(),
            "IsNotIn" => listed().map(Test::not),
            "Equals" => one(),
            "NotEquals" => one().map(Test::not),
            "MinLength" => length(">=", number(0)?),
            "MaxLength" => length("<=", number(0)?),
            "Length" => {
                let least = length(">=", number(0)?)?;
                match self.arguments.len() {
                    1 => Some(least),
                    _ => Some(least.and(length("<=", number(1)?)?)),
                }
            }
            "Min" => amount(">=", number(0)?),
            "Max" => amount("<=", number(0)?),
            "IsPositive" => amount(">", 0),
            "IsNegative" => amount("<", 0),
            "Contains" => Test::part(&text()?, false, false),
            "NotContains" => Test::part(&text()?, false, false).map(Test::not),
            "Matches" if is_text => {
                let (pattern, flags) = self.pattern.as_ref()?;
                Test::js_pattern(pattern, flags)
            }
            _ => None,
        }
    }
}
