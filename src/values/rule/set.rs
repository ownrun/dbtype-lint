//! A set of characters.

/// A set of characters as sorted, separate ranges. Never holds U+0000, which PostgreSQL cannot
/// store, or surrogates, which are not characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set(pub(super) Vec<(u32, u32)>);

impl Set {
    const LAST: u32 = 0x10_ffff;

    pub fn new(ranges: impl IntoIterator<Item = (u32, u32)>) -> Self {
        let mut ranges: Vec<_> = ranges
            .into_iter()
            .flat_map(|(from, to)| {
                [
                    (from.max(1), to.min(0xd7ff)),
                    (from.max(0xe000), to.min(Self::LAST)),
                ]
            })
            .filter(|(from, to)| from <= to)
            .collect();
        ranges.sort_unstable();
        let merged = ranges
            .into_iter()
            .fold(Vec::new(), |mut merged, (from, to)| {
                match merged.last_mut() {
                    Some((_, end)) if from <= *end + 1 => *end = to.max(*end),
                    _ => merged.push((from, to)),
                }
                merged
            });
        Self(merged)
    }

    pub fn all() -> Self {
        Self::new([(1, Self::LAST)])
    }

    pub fn none() -> Self {
        Self(Vec::new())
    }

    pub fn of(accepts: impl Fn(char) -> bool) -> Self {
        Self::new(
            (1..=Self::LAST)
                .filter_map(char::from_u32)
                .filter(|c| accepts(*c))
                .map(|c| (u32::from(c), u32::from(c))),
        )
    }

    pub fn not(&self) -> Self {
        let starts = std::iter::once(1).chain(self.0.iter().map(|(_, to)| to + 1));
        let ends = self
            .0
            .iter()
            .map(|(from, _)| from - 1)
            .chain(std::iter::once(Self::LAST));
        Self::new(starts.zip(ends))
    }

    pub fn or(&self, other: &Self) -> Self {
        Self::new(self.0.iter().chain(&other.0).copied())
    }

    pub fn and(&self, other: &Self) -> Self {
        self.not().or(&other.not()).not()
    }

    pub fn minus(&self, other: &Self) -> Self {
        self.and(&other.not())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, c: char) -> bool {
        self.0
            .iter()
            .any(|(from, to)| (*from..=*to).contains(&u32::from(c)))
    }

    pub fn is_ascii(&self) -> bool {
        self.0.last().is_none_or(|(_, to)| *to < 0x80)
    }

    /// One character of the set, readable if possible.
    pub(super) fn sample(&self) -> Option<char> {
        let readable = ('!'..='~').find(|c| self.has(*c));
        readable.or_else(|| self.0.first().and_then(|(from, _)| char::from_u32(*from)))
    }

    /// The set in words, such as `U+00A0, U+2000 to U+200A`.
    pub fn describe(&self) -> String {
        const SHOWN: usize = 6;
        let name = |code: u32| match char::from_u32(code) {
            Some(c) if c.is_ascii_graphic() => format!("`{c}`"),
            _ => format!("U+{code:04X}"),
        };
        // U+D800 to U+DFFF are not characters, so this is one range for a reader.
        let ranges = self.0.iter().fold(Vec::new(), |mut ranges, (from, to)| {
            match ranges.last_mut() {
                Some((_, end)) if (*end, *from) == (0xd7ff, 0xe000) => *end = *to,
                _ => ranges.push((*from, *to)),
            }
            ranges
        });
        let shown: Vec<_> = ranges
            .iter()
            .take(SHOWN)
            .map(|(from, to)| {
                if from == to {
                    name(*from)
                } else {
                    format!("{} to {}", name(*from), name(*to))
                }
            })
            .collect();
        let count: u32 = self.0.iter().map(|(from, to)| to - from + 1).sum();
        let more = if ranges.len() > SHOWN { ", ..." } else { "" };
        let plural = if count == 1 { "" } else { "s" };
        format!("{}{more} ({count} character{plural})", shown.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_are_exact() {
        let digits = Set::of(|c| c.is_ascii_digit());
        assert_eq!(digits, Set::new([(0x35, 0x39), (0x30, 0x34)]));
        assert_eq!(digits.not().not(), digits);
        assert_eq!(digits.or(&digits.not()), Set::all());
        assert!(digits.and(&digits.not()).is_empty());
        assert_eq!(digits.describe(), "`0` to `9` (10 characters)");
    }
}
