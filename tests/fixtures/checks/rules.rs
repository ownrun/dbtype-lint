// Checks in many styles. `run.sh` asks Rust which values each type can hold.
// `Part...`: the linter cannot read a step, so it may only accept more.
use std::str::FromStr;
use std::sync::LazyLock;

use nutype::nutype;
use regex::Regex;

type Bad = String;

macro_rules! ensure {
    ($test:expr, $why:expr) => {
        if !$test {
            return Err($why.into());
        }
    };
}

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[a-z]+$").unwrap());
static EITHER: LazyLock<Regex> = LazyLock::new(|| Regex::new("^ab$|^[0-9]+$").unwrap());
const LETTERS: &[&str] = &["a", "b"];
const LARGEST: usize = 2 * (1 + 1);
const TOP: i32 = (1 << 3) - 1;

pub struct Length(String);
impl Length {
    pub fn new(value: String) -> Result<Self, Bad> {
        let count = value.chars().count();
        if count < 2 || LARGEST < count {
            return Err("length".into());
        }
        Ok(Self(value))
    }
}

pub struct InRange(String);
impl InRange {
    pub fn parse(value: &str) -> Option<Self> {
        if !(1..3).contains(&value.chars().count()) {
            return None;
        }
        Some(Self(value.to_string()))
    }
}

pub struct UpTo(String);
impl TryFrom<String> for UpTo {
    type Error = Bad;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (..=2).contains(&value.chars().count()) {
            Ok(Self(value))
        } else {
            Err("long".into())
        }
    }
}

pub struct Other(String);
impl FromStr for Other {
    type Err = Bad;
    fn from_str(value: &str) -> Result<Self, Bad> {
        if value.is_empty() {
            Err("empty".into())
        } else {
            Ok(Self(value.to_owned()))
        }
    }
}

pub struct Matching(String);
impl Matching {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !WORD.is_match(&value) {
            return Err("pattern".into());
        }
        Ok(Self(value))
    }
}

pub struct Either(String);
impl Either {
    pub fn new(value: String) -> Result<Self, Bad> {
        ensure!(EITHER.is_match(&value), "pattern");
        Ok(Self(value))
    }
}

pub struct Unlike(String);
impl Unlike {
    pub fn new(value: String) -> Result<Self, Bad> {
        if WORD.is_match(&value) {
            return Err("pattern".into());
        }
        Ok(Self(value))
    }
}

pub struct Listed(String);
impl Listed {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !matches!(value.as_str(), "a" | "b" | ("ab")) {
            return Err("word".into());
        }
        Ok(Self(value))
    }
}

pub struct Unlisted(String);
impl Unlisted {
    pub fn new(value: String) -> Result<Self, Bad> {
        if LETTERS.contains(&value.as_str()) || ["c", "z"].contains(&value.as_str()) {
            return Err("word".into());
        }
        Ok(Self(value))
    }
}

pub struct Same(String);
impl Same {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value != "a" && value != "abc" {
            return Err("word".into());
        }
        Ok(Self(value))
    }
}

pub struct Characters(String);
impl Characters {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.is_empty()
            || !value
                .chars()
                .all(|c| c.is_ascii_lowercase() || matches!(c, '-' | '0'..='9'))
        {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct Spaced(String);
impl Spaced {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.chars().any(char::is_whitespace) || value.contains(['-', '.']) {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct Hex(String);
impl Hex {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !value
            .chars()
            .all(|c: char| c.is_ascii_hexdigit() && !(c == 'a'))
        {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct Bytewise(String);
impl Bytewise {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !value
            .bytes()
            .all(|b| ('a'..='z').contains(&(b as char)) || b == b'_')
        {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct Starting(String);
impl Starting {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !value.starts_with('a') || value.ends_with(char::is_numeric) {
            return Err("ends".into());
        }
        Ok(Self(value))
    }
}

pub struct Ending(String);
impl Ending {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.starts_with(|c: char| c.is_ascii_digit()) || !value.ends_with("c") {
            return Err("ends".into());
        }
        Ok(Self(value))
    }
}

pub struct Holding(String);
impl Holding {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !value.contains("b") || value.contains("bc") {
            return Err("part".into());
        }
        Ok(Self(value))
    }
}

pub struct First(String);
impl First {
    pub fn new(value: String) -> Result<Self, Bad> {
        let mut chars = value.chars();
        let Some(first) = chars.next() else {
            return Err("empty".into());
        };
        if !first.is_ascii_alphabetic() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct Around(String);
impl Around {
    pub fn new(value: String) -> Result<Self, Bad> {
        let Some((before, after)) = value.split_once('_') else {
            return Err("no line".into());
        };
        if before.is_empty() || after.is_empty() {
            return Err("empty".into());
        }
        Ok(Self(value))
    }
}

pub struct Trimmed(String);
impl Trimmed {
    pub fn new(value: &str) -> Result<Self, Bad> {
        let value = value.trim();
        if value.is_empty() {
            return Err("empty".into());
        }
        Ok(Self(value.to_owned()))
    }
}

pub struct IsTrimmed(String);
impl IsTrimmed {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value != value.trim() {
            return Err("spaces".into());
        }
        Ok(Self(value))
    }
}

pub struct Raised(String);
impl Raised {
    pub fn new(value: &str) -> Result<Self, Bad> {
        let value = value.to_ascii_uppercase();
        if value.chars().count() > 3 {
            return Err("long".into());
        }
        Ok(Self(value))
    }
}

pub struct Lowered(String);
impl Lowered {
    pub fn new(value: &str) -> Self {
        Self(value.to_ascii_lowercase())
    }
}

pub struct Followed(String);
impl Followed {
    pub fn new(value: String) -> Result<Self, Bad> {
        check_word(&value)?;
        Self::check_length(&value)?;
        Ok(Self(value))
    }
    fn check_length(value: &str) -> Result<(), Bad> {
        match value.chars().count() {
            1..=3 => Ok(()),
            _ => Err("length".into()),
        }
    }
}
fn check_word(word: &str) -> Result<(), Bad> {
    if word.chars().any(|c| !c.is_ascii_alphabetic()) {
        return Err("characters".into());
    }
    Ok(())
}

pub struct Answered(String);
impl Answered {
    pub fn new(value: String) -> Result<Self, Bad> {
        if is_good(&value) {
            Ok(Self(value))
        } else {
            Err("bad".into())
        }
    }
}
fn is_good(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_digit())
}

pub struct PartNested(Length);
impl PartNested {
    pub fn new(value: Length) -> Result<Self, Bad> {
        if value.0.starts_with('a') {
            Ok(Self(value))
        } else {
            Err("start".into())
        }
    }
}

pub struct Typed(String);
impl Typed {
    pub fn new(value: String) -> Result<Self, Bad> {
        let count: usize = value.chars().count();
        let text: &str = &value;
        if count == 3 || text == "a" {
            return Err("this one".into());
        }
        return Ok(Self(value));
    }
}

pub struct PartBytes(String);
impl PartBytes {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.len() > 3 {
            return Err("long".into());
        }
        Ok(Self(value))
    }
}

pub struct PartParsed(String);
impl PartParsed {
    pub fn new(value: String) -> Result<Self, Bad> {
        let Ok(number) = value.parse::<u8>() else {
            return Err("no number".into());
        };
        if number > 9 || value.chars().count() > 1 {
            return Err("large".into());
        }
        Ok(Self(value))
    }
}

pub struct PartLoop(String);
impl PartLoop {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.is_empty() {
            return Err("empty".into());
        }
        for c in value.chars() {
            if c == 'z' {
                return Err("z".into());
            }
        }
        Ok(Self(value))
    }
}

pub struct PartCut(String);
impl PartCut {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.get(..1).is_some_and(|first| first == "a") {
            return Err("a".into());
        }
        Ok(Self(value))
    }
}

pub struct PartSign(i32);
impl PartSign {
    pub fn new(value: i32) -> Result<Self, Bad> {
        if value % 2 == 1 {
            return Err("odd".into());
        }
        Ok(Self(value))
    }
}

pub struct Amount(i32);
impl Amount {
    pub fn new(value: i32) -> Result<Self, Bad> {
        if value < 0 || value > TOP {
            return Err("amount".into());
        }
        Ok(Self(value))
    }
}

pub struct Between(i32);
impl TryFrom<i32> for Between {
    type Error = Bad;
    fn try_from(value: i32) -> Result<Self, Bad> {
        if !(1..100).contains(&value) || 50 == value || value == 7 {
            return Err("amount".into());
        }
        Ok(Self(value))
    }
}

pub struct Named(i32);
impl Named {
    pub fn new(value: i32) -> Option<Self> {
        matches!(value, 1 | 2 | 6..=8).then(|| Self(value))
    }
}

pub struct Small(u8);
impl Small {
    pub fn new(value: u8) -> Result<Self, Bad> {
        if value >= u8::MAX - 200 {
            return Err("amount".into());
        }
        Ok(Self(value))
    }
}

pub struct Above(i32);
impl Above {
    pub fn new(value: i32) -> Result<Self, Bad> {
        if 3 >= value || i32::MAX <= value {
            return Err("amount".into());
        }
        Ok(Self(value))
    }
}

pub struct Every(i32);
impl Every {
    pub fn new(value: i32) -> Self {
        Self(value)
    }
}

#[nutype(sanitize(trim), validate(not_empty, len_char_max = 3))]
pub struct Short(String);

#[nutype(sanitize(uppercase), validate(len_char_min = 2, len_char_max = LARGEST))]
pub struct Loud(String);

#[nutype(validate(regex = WORD, predicate = |value| !value.starts_with('a')))]
pub struct Checked(String);

#[nutype(validate(greater = 0, less_or_equal = 99))]
pub struct Percent(i32);

#[nutype(validate(greater_or_equal = -5, less = 100, predicate = |value| *value != 0))]
pub struct Offset(i32);

#[nutype(sanitize(with = |value: String| value.replace('a', "b")), validate(not_empty))]
pub struct PartReplaced(String);

pub struct PartTurned(String);
impl PartTurned {
    pub fn new(value: String) -> Result<Self, Bad> {
        if value.is_empty() {
            return Err("empty".into());
        }
        let value = value.to_ascii_uppercase();
        Ok(Self(value))
    }
}

pub struct PartMutable(String);
impl PartMutable {
    pub fn new(mut value: String) -> Result<Self, Bad> {
        value.retain(|c| c != 'z');
        if value.is_empty() {
            return Err("empty".into());
        }
        Ok(Self(value))
    }
}

pub struct Matched(String);
impl Matched {
    pub fn new(value: String) -> Result<Self, Bad> {
        match value.as_str() {
            "a" | "ab" => Err("word".into()),
            _ => Ok(Self(value)),
        }
    }
}

pub struct Counted(i32);
impl Counted {
    pub fn new(value: i32) -> Option<Self> {
        match value {
            ..0 | 5 | 100.. => None,
            _ => Some(Self(value)),
        }
    }
}

pub struct Unanswered(String);
impl Unanswered {
    pub fn new(value: String) -> Result<Self, Bad> {
        if is_good(&value) || Self::is_short(&value) {
            return Err("bad".into());
        }
        Ok(Self(value))
    }
    fn is_short(word: &str) -> bool {
        matches!(word.chars().count(), 0 | 2)
    }
}

pub struct Cased(String);
impl Cased {
    pub fn new(value: String) -> Result<Self, Bad> {
        if !value
            .chars()
            .all(|c: char| c.is_alphanumeric() && !c.is_uppercase())
        {
            return Err("characters".into());
        }
        Ok(Self(value))
    }
}

pub struct PartGuarded(i32);
impl PartGuarded {
    pub fn new(value: i32) -> Result<Self, Bad> {
        match value {
            n if n < 0 => Err("small".into()),
            _ => Ok(Self(value)),
        }
    }
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Lowercase {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "UPPERCASE")]
pub enum UppercaseUpper {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "PascalCase")]
pub enum Pascalcase {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "camelCase")]
pub enum Camelcase {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum SnakeCase {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ScreamingSnakeCaseUpper {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "kebab-case")]
pub enum KebabCase {
    InReview,
    #[sqlx(rename = "a")]
    First,
}

pub struct Fielded {
    text: String,
}
impl Fielded {
    pub fn new(value: &str) -> Result<Self, Bad> {
        if value.trim().is_empty() || value.ends_with(['a', 'b']) {
            return Err("empty".into());
        }
        Ok(Self {
            text: String::from(value),
        })
    }
}

pub struct PartChained(String);
impl PartChained {
    pub fn new(value: String) -> Result<Self, Bad> {
        let is_short = value.chars().count() < 4;
        (value.contains('b') && !value.starts_with(char::is_uppercase))
            .then_some(Self(value))
            .ok_or("bad".to_string())
            .and_then(|one| {
                if is_short {
                    Ok(one)
                } else {
                    Err("long".into())
                }
            })
    }
}

pub struct Kept(String);
impl Kept {
    pub fn new(value: String) -> Result<Self, Bad> {
        (value.ends_with(['c', '1']) && value.contains('b'))
            .then_some(Self(value))
            .ok_or_else(|| "bad".to_string())
    }
}

pub struct Lowest(i32);
impl Lowest {
    pub fn new(value: i32) -> Result<Self, Bad> {
        if value == i32::MIN || value > (LARGEST as i32) + 1 {
            return Err("amount".into());
        }
        Ok(Self(value))
    }
}
