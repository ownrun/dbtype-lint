//! Read the rules of a value: the annotations of Bean Validation, and what a constructor checks.

use std::collections::BTreeSet;

use crate::Values;
use crate::code::{File, Literal};
use crate::java::Java;
use crate::java::body::Body;
use crate::java::model::{Class, Member};
use crate::java::tree::grammar;
use crate::report::Unreadable;
use crate::rust::Reading;
use crate::values::amount::Amounts;
use crate::values::checks::{self, Step, Test};
use crate::values::rule::Set;

impl Java {
    /// What the constructor of a class with one value checks.
    pub(super) fn checked(
        &self,
        class: &Class,
        member: &Member,
        base: &Values,
    ) -> Option<Result<Vec<Step>, Unreadable>> {
        let (path, text, at) = class.checks.as_ref()?;
        let file = File { path, text };
        let tree = file.parse(&grammar(path))?;
        let name = tree.root_node().descendant_for_byte_range(*at, *at)?;
        let mut body = Body {
            file,
            field: &member.name,
            is_text: matches!(base, Values::Text(_)),
            literal: &|value| self.literal(value, class, 0),
            pattern: &|value| self.pattern(value, class),
            names: BTreeSet::new(),
        };
        Some(body.steps(name.parent()?))
    }

    /// `@Size(max = 20)` and the others of Jakarta Validation.
    pub(super) fn rules(
        &self,
        class: &Class,
        member: &Member,
        base: &Values,
    ) -> Option<Result<Reading, Unreadable>> {
        /// They check nothing.
        const PLAIN: &[&str] = &[
            "Column",
            "Id",
            "GeneratedValue",
            "Basic",
            "Lob",
            "Version",
            "NotNull",
            "NonNull",
            "Nonnull",
            "Nullable",
            "CreationTimestamp",
            "UpdateTimestamp",
            "CreatedBy",
            "LastModifiedBy",
            "CreatedDate",
            "LastModifiedDate",
            "ColumnDefault",
            "Comment",
            "JsonProperty",
            "JsonIgnore",
            "Schema",
            "Getter",
            "Setter",
            "Default",
            "Exclude",
            "Include",
            "ToString",
            "EqualsAndHashCode",
            "NaturalId",
            "Access",
            "SequenceGenerator",
            "GenericGenerator",
            "TableGenerator",
            "Audited",
            "NotAudited",
            "Deprecated",
            "Serial",
            "SuppressWarnings",
            "JvmField",
            "ApiModelProperty",
            "Generated",
            "Immutable",
        ];
        let is_text = matches!(base, Values::Text(_));
        let mut has_rule = false;
        let mut all = Test::Always;
        for one in member.annotations.iter().filter(|one| one.is_for_field) {
            if PLAIN.contains(&one.name.as_str()) {
                continue;
            }
            let number = |names: &[&str]| match self.literal(one.argument(names)?, class, 0)? {
                Literal::Number(number) => Some(number),
                Literal::Text(_) => None,
            };
            // An argument that cannot be read is no missing one.
            let limit = |name: &str, other: i128| match one.argument(&[name]) {
                Some(_) => number(&[name]),
                None => Some(other),
            };
            let least = |least: i128| Some(Test::number(&Amounts::from(least)));
            let most = |most: i128| Some(Test::number(&Amounts::to(most)));
            let has_group = one.argument(&["groups"]).is_some();
            let test = match one.name.as_str() {
                _ if has_group => None,
                "Size" | "Length" if is_text => limit("min", 0)
                    .zip(limit("max", i32::MAX.into()))
                    .map(|sizes| Test::units(Amounts::new([sizes]), 2, member.place.clone())),
                "NotEmpty" if is_text => Some(Test::length(&Amounts::from(1))),
                // `trim` of Java takes away all up to the space.
                "NotBlank" if is_text => Some(Test::every(&Set::of(|c| c <= ' ')).not()),
                "Pattern" if is_text && one.argument(&["flags"]).is_none() => one
                    .argument(&["regexp"])
                    .and_then(|value| self.text(value, class, 0))
                    .and_then(|text| Test::java_pattern(&text)),
                "Min" if !is_text => number(&["value"]).and_then(least),
                "Max" if !is_text => number(&["value"]).and_then(most),
                "Positive" if !is_text => least(1),
                "PositiveOrZero" if !is_text => least(0),
                "Negative" if !is_text => most(-1),
                "NegativeOrZero" if !is_text => most(0),
                _ => None,
            };
            has_rule |= test.is_some();
            all = all.and(test.unwrap_or_else(|| {
                Test::Unread(Unreadable {
                    what: format!("cannot read the check `@{}`", one.name),
                    place: member.place.clone(),
                })
            }));
        }
        has_rule.then(|| checks::reading(&[Step::Must(all)], (base, base), &member.place))
    }
}
