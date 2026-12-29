//! The common form of a rule about bytes: which lengths are allowed after each first byte.

use crate::values::amount::{self, Amounts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bytes {
    empty: bool,
    /// The allowed lengths of a value that starts with the byte 0, 1 and so on. Never 0.
    lengths: Vec<Amounts>,
}

impl Bytes {
    pub fn any() -> Self {
        Self::length(&Amounts::from(0))
    }

    /// Any bytes with one of these lengths.
    pub fn length(allowed: &Amounts) -> Self {
        Self {
            empty: allowed.has(0),
            lengths: vec![allowed.and(&Amounts::from(1)); 256],
        }
    }

    /// Whether the value starts with this byte. An empty one never does.
    pub fn starts_with(byte: u8, answer: bool) -> Self {
        let lengths = (0..=u8::MAX).map(|first| match (first == byte) == answer {
            true => Amounts::from(1),
            false => Amounts::new([]),
        });
        Self {
            empty: !answer,
            lengths: lengths.collect(),
        }
    }

    fn both(&self, other: &Self, join: fn(&Amounts, &Amounts) -> Amounts) -> Vec<Amounts> {
        let pairs = self.lengths.iter().zip(&other.lengths);
        pairs.map(|(a, b)| join(a, b)).collect()
    }

    pub fn and(&self, other: &Self) -> Self {
        Self {
            empty: self.empty && other.empty,
            lengths: self.both(other, Amounts::and),
        }
    }

    pub fn or(&self, other: &Self) -> Self {
        Self {
            empty: self.empty || other.empty,
            lengths: self.both(other, Amounts::or),
        }
    }

    /// A value that is here and not in the other, in words.
    pub fn beyond(&self, other: &Self) -> Option<String> {
        if self.empty && !other.empty {
            return Some("0 bytes".to_owned());
        }
        let pairs = self.lengths.iter().zip(&other.lengths);
        let mut missing = pairs.map(|(a, b)| a.beyond(b)).zip(0_u8..=u8::MAX);
        missing.find_map(|(length, first)| {
            length.map(|length| format!("{length} bytes, the first is {first}"))
        })
    }

    fn all_lengths(&self) -> Amounts {
        let empty = Amounts::new(self.empty.then_some((0, 0)));
        self.lengths.iter().fold(empty, |all, more| all.or(more))
    }

    fn first_bytes(&self) -> Amounts {
        let used = self.lengths.iter().zip(0_i128..);
        Amounts::new(
            used.filter(|(lengths, _)| lengths.first().is_some())
                .map(|(_, first)| (first, first)),
        )
    }
}

/// Every difference between the two rules in words. Empty if they accept the same values.
pub fn differences(sql: &Bytes, rust: &Bytes, code: &str) -> Vec<String> {
    let parts = [
        amount::differences(
            "number of bytes",
            &sql.all_lengths(),
            &rust.all_lengths(),
            code,
        ),
        amount::differences("first byte", &sql.first_bytes(), &rust.first_bytes(), code),
    ]
    .concat();
    if !parts.is_empty() {
        return parts;
    }
    // The same lengths and first bytes, in other combinations.
    [("SQL", sql.beyond(rust)), (code, rust.beyond(sql))]
        .into_iter()
        .filter_map(|(side, value)| Some(format!("example: only {side} accepts {}", value?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the rule accepts a value with this length and first byte.
    fn has(rule: &Bytes, length: i128, first: usize) -> bool {
        match length {
            0 => rule.empty,
            _ => rule.lengths[first].has(length),
        }
    }

    #[test]
    fn combinations_are_exact() {
        let rules = [
            Bytes::any(),
            Bytes::length(&Amounts::from(2)),
            Bytes::length(&Amounts::to(1)),
            Bytes::length(&Amounts::one(0)),
            Bytes::starts_with(2, true),
            Bytes::starts_with(2, false),
            Bytes::starts_with(0, true),
            Bytes::starts_with(2, true).or(&Bytes::length(&Amounts::one(3))),
            Bytes::starts_with(2, true).and(&Bytes::length(&Amounts::one(3))),
        ];
        let values: Vec<_> = (0..5)
            .flat_map(|length| (0..4).map(move |first| (length, first)))
            .collect();
        rules.iter().for_each(|a| {
            rules.iter().for_each(|b| {
                let same = values
                    .iter()
                    .all(|(length, first)| has(a, *length, *first) == has(b, *length, *first));
                assert_eq!(differences(a, b, "Rust").is_empty(), same, "{a:?} {b:?}");
                assert_eq!(a.beyond(b).is_none() && b.beyond(a).is_none(), same);
                values.iter().for_each(|(length, first)| {
                    let (in_a, in_b) = (has(a, *length, *first), has(b, *length, *first));
                    assert_eq!(has(&a.and(b), *length, *first), in_a && in_b);
                    assert_eq!(has(&a.or(b), *length, *first), in_a || in_b);
                });
            });
        });
    }
}
