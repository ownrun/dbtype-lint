//! Read the rules in the tags `validate` and `binding` of Go.

use crate::Values;
use crate::code::Literal;
use crate::report::{Place, Unreadable};
use crate::rust::Reading;
use crate::values::amount::Amounts;
use crate::values::checks::{self, Step, Test};

/// The rule in `validate:"required,oneof=new done"`, if the tag has one.
pub fn tag(rules: &[&str], base: &Values, place: &Place) -> Option<Result<Reading, Unreadable>> {
    let is_text = matches!(base, Values::Text(_));
    let empty = || match is_text {
        true => Test::length(&Amounts::one(0)),
        false => Test::number(&Amounts::one(0)),
    };
    let mut has_rule = false;
    let mut all = Test::Always;
    for rule in rules.iter().filter(|rule| **rule != "-") {
        // What comes after `omitempty` is only for values that are not empty.
        let test = rule
            .rsplit(',')
            .fold(Test::Always, |rest, part| match part.trim() {
                "omitempty" | "omitzero" => empty().or(rest),
                "required" => empty().not().and(rest),
                "omitnil" | "" => rest,
                part => {
                    has_rule = true;
                    let what = format!("cannot read the check `{part}`");
                    let place = place.clone();
                    let test = tag_part(part, is_text);
                    let test = test.unwrap_or(Test::Unread(Unreadable { what, place }));
                    test.and(rest)
                }
            });
        all = all.and(test);
    }
    has_rule.then(|| checks::reading(&[Step::Must(all)], (base, base), place))
}

/// One check of the package `validator`.
fn tag_part(part: &str, is_text: bool) -> Option<Test> {
    // `a|b` is one of two checks, and `0x2C` is a comma.
    if part.contains(['|', '\'']) || part.contains("0x") {
        return None;
    }
    let (name, value) = part.split_once('=').unwrap_or((part, ""));
    let sized = |op: &str| {
        let amounts = checks::compared_with(op, value.parse().ok()?)?;
        Some(match is_text {
            true => Test::length(&amounts),
            false => Test::number(&amounts),
        })
    };
    let listed = |words: Vec<&str>| {
        let words = words.into_iter().map(|word| match is_text {
            true => Some(Literal::Text(word.to_owned())),
            false => word.parse().ok().map(Literal::Number),
        });
        Test::listed(&words.collect::<Option<_>>()?)
    };
    match name {
        "min" | "gte" => sized(">="),
        "max" | "lte" => sized("<="),
        "gt" => sized(">"),
        "lt" => sized("<"),
        "len" => sized("=="),
        "eq" => listed(vec![value]),
        "ne" => listed(vec![value]).map(Test::not),
        "oneof" if !value.trim().is_empty() => listed(value.split_whitespace().collect()),
        "alpha" if is_text => Test::go_pattern("^[a-zA-Z]+$"),
        "alphanum" if is_text => Test::go_pattern("^[a-zA-Z0-9]+$"),
        "number" if is_text => Test::go_pattern("^[0-9]+$"),
        "numeric" if is_text => Test::go_pattern(r"^[-+]?[0-9]+(?:\.[0-9]+)?$"),
        "hexadecimal" if is_text => Test::go_pattern("^(0[xX])?[0-9a-fA-F]+$"),
        "startswith" if is_text => Test::part(value, true, false),
        "endswith" if is_text => Test::part(value, false, true),
        "contains" if is_text => Test::part(value, false, false),
        _ => None,
    }
}
