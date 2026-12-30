//! The common form of a rule about a whole number or a number of bytes.

/// Whole numbers as sorted, separate ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Amounts(Vec<(i128, i128)>);

impl Amounts {
    pub fn new(ranges: impl IntoIterator<Item = (i128, i128)>) -> Self {
        let mut ranges: Vec<_> = ranges.into_iter().filter(|(from, to)| from <= to).collect();
        ranges.sort_unstable();
        Self(
            ranges
                .into_iter()
                .fold(Vec::new(), |mut merged, (from, to)| {
                    match merged.last_mut() {
                        Some((_, end)) if from <= end.saturating_add(1) => *end = to.max(*end),
                        _ => merged.push((from, to)),
                    }
                    merged
                }),
        )
    }

    pub fn from(limit: i128) -> Self {
        Self::new([(limit, i128::MAX)])
    }

    pub fn to(limit: i128) -> Self {
        Self::new([(i128::MIN, limit)])
    }

    pub fn one(value: i128) -> Self {
        Self::new([(value, value)])
    }

    /// All numbers of a signed type with this many bits.
    pub fn signed(bits: u32) -> Self {
        let half = 1_i128 << (bits - 1);
        Self::new([(-half, half - 1)])
    }

    pub fn or(&self, other: &Self) -> Self {
        Self::new(self.0.iter().chain(&other.0).copied())
    }

    pub fn and(&self, other: &Self) -> Self {
        Self::new(self.0.iter().flat_map(|(from, to)| {
            let limit = move |(low, high): &(i128, i128)| (*from.max(low), *to.min(high));
            other.0.iter().map(limit)
        }))
    }

    /// Everything but this value.
    pub fn except(value: i128) -> Self {
        Self::to(value.saturating_sub(1)).or(&Self::from(value.saturating_add(1)))
    }

    pub fn not(&self) -> Self {
        let mut ranges = Vec::new();
        let mut next = Some(i128::MIN);
        self.0.iter().for_each(|(from, to)| {
            if let Some(start) = next {
                ranges.push((start, from.saturating_sub(1)));
            }
            next = to.checked_add(1);
        });
        ranges.extend(next.map(|start| (start, i128::MAX)));
        // Nothing is below the smallest number.
        ranges.retain(|(from, to)| (*from, *to) != (i128::MIN, i128::MIN));
        Self::new(ranges)
    }

    pub fn first(&self) -> Option<i128> {
        self.0.first().map(|(from, _)| *from)
    }

    pub fn last(&self) -> Option<i128> {
        self.0.last().map(|(_, to)| *to)
    }

    pub fn ranges(&self) -> impl Iterator<Item = (i128, i128)> {
        self.0.iter().copied()
    }

    pub fn has(&self, value: i128) -> bool {
        self.0
            .iter()
            .any(|(from, to)| (from..=to).contains(&&value))
    }

    /// The first value that is here and not in the other.
    pub fn beyond(&self, other: &Self) -> Option<i128> {
        self.0.iter().find_map(|(from, to)| {
            // The ranges are sorted and never touch, so only one can hold `from`.
            let holder = other
                .0
                .iter()
                .find(|(low, high)| low <= from && from <= high);
            match holder {
                None => Some(*from),
                Some((_, end)) if end < to => Some(end + 1),
                Some(_) => None,
            }
        })
    }

    fn describe(&self) -> String {
        let ranges: Vec<_> = self
            .0
            .iter()
            .map(|(from, to)| match (*from, *to) {
                (from, to) if from == to => from.to_string(),
                (i128::MIN, i128::MAX) => "any".to_owned(),
                (i128::MIN, to) => format!("up to {to}"),
                (from, i128::MAX) => format!("{from} or more"),
                (from, to) => format!("{from} to {to}"),
            })
            .collect();
        if ranges.is_empty() {
            "none".to_owned()
        } else {
            ranges.join(", ")
        }
    }
}

/// Every difference between the two rules in words. Empty if they accept the same values.
pub fn differences(what: &str, sql: &Amounts, rust: &Amounts, code: &str) -> Vec<String> {
    if sql == rust {
        return Vec::new();
    }
    let example = |side: &str, value: Option<i128>| {
        value.map(|value| format!("example: only {side} accepts {value}"))
    };
    std::iter::once(format!(
        "{what}: SQL allows {}, {code} allows {}",
        sql.describe(),
        rust.describe()
    ))
    .chain(example("SQL", sql.beyond(rust)))
    .chain(example(code, rust.beyond(sql)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All sets of the numbers 0 to 6, each as ranges and as a list of answers.
    fn sets() -> Vec<(Amounts, Vec<bool>)> {
        (0_u32..128)
            .map(|bits| {
                let has: Vec<bool> = (0..7).map(|at| bits >> at & 1 == 1).collect();
                let members = (0..7).filter(|at| bits >> at & 1 == 1);
                (Amounts::new(members.map(|at| (at, at))), has)
            })
            .collect()
    }

    #[test]
    fn ranges_are_exact() {
        let sets = sets();
        sets.iter().for_each(|(a, in_a)| {
            sets.iter().for_each(|(b, in_b)| {
                let expect = |keep: fn(bool, bool) -> bool| {
                    let members = in_a.iter().zip(in_b).zip(0..);
                    Amounts::new(
                        members
                            .filter(|((a, b), _)| keep(**a, **b))
                            .map(|(_, at)| (at, at)),
                    )
                };
                assert_eq!(a.and(b), expect(|a, b| a && b));
                assert_eq!(a.or(b), expect(|a, b| a || b));
                assert_eq!(a.and(&b.not()), expect(|a, b| a && !b));
                let only_a = in_a.iter().zip(in_b).position(|(a, b)| *a && !*b);
                assert_eq!(
                    a.beyond(b),
                    only_a.and_then(|at| i128::try_from(at).ok()),
                    "{a:?} {b:?}"
                );
                assert_eq!(differences("number", a, b, "Rust").is_empty(), in_a == in_b);
            });
        });
    }
}
