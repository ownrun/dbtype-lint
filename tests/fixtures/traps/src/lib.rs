const MAX: usize = 63;

/// `MAX` has another value in the other file.
pub struct Short(String);

impl Short {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > MAX {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

/// The other file has a type of this name that fits.
pub struct Twice(String);

impl Twice {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > 63 {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

/// The first test uses the characters up, so the second one sees none.
pub struct UsedUp(String);

impl UsedUp {
    pub fn new(s: &str) -> Result<Self, Error> {
        let mut chars = s.chars();
        if !chars.all(|c| c.is_ascii_alphabetic()) {
            return Err(Error);
        }
        if !chars.all(|c| c.is_ascii_lowercase()) {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

pub struct FromNumber(u32);

impl TryFrom<u32> for FromNumber {
    type Error = Error;

    fn try_from(value: u32) -> Result<Self, Error> {
        if value == 0 {
            return Err(Error);
        }
        Ok(Self(value))
    }
}

#[nutype(derive(Debug))]
pub struct OtherField(Uuid);

/// The database uses `sqlx`, not `serde`.
#[sqlx(rename_all = "lowercase")]
pub enum State {
    On,
    #[serde(rename = "OFF")]
    Off,
}

#[serde(rename_all = "lowercase")]
pub enum SplitName {
    On,
    #[serde(rename(serialize = "x", deserialize = "y"))]
    Off,
}

/// `as_str` and `serde` give different texts.
#[serde(rename_all = "snake_case")]
pub enum Dotted {
    SessionLogin,
}

impl Dotted {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionLogin => "session.login",
        }
    }
}

pub struct OpenField(pub String);

impl OpenField {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > 9 {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

#[derive(Deserialize)]
pub struct OpenJson(String);

impl OpenJson {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > 9 {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

/// One function checks the text and another one does not.
pub struct BackDoor(String);

impl BackDoor {
    pub fn new(s: &str) -> Result<Self, Error> {
        if s.chars().count() > 9 {
            return Err(Error);
        }
        Ok(Self(s.to_owned()))
    }
}

impl From<String> for BackDoor {
    fn from(s: String) -> Self {
        Self(s)
    }
}

#[nutype(validate(not_empty))]
pub struct BadDefault(String);

/// JSON gets these texts. Nothing shows what the database gets.
#[serde(rename_all = "lowercase")]
pub enum JsonOnly {
    On,
    Off,
}

#[derive(sqlx::Type)]
#[repr(i32)]
pub enum AsNumber {
    On,
}

#[cfg_attr(feature = "a", sqlx(rename_all = "lowercase"))]
#[cfg_attr(not(feature = "a"), sqlx(rename_all = "UPPERCASE"))]
pub enum TwoStyles {
    On,
}

/// `strum` writes `a1b`, `serde` writes `a1_b`.
#[strum(serialize_all = "snake_case")]
pub enum Unclear {
    A1B,
}

/// Digits are fine before the colon, not after it.
#[nutype(validate(with = WrongSide::check, error = Error))]
pub struct WrongSide(String);

impl WrongSide {
    fn check(s: &str) -> Result<(), Error> {
        let Some((before, after)) = s.split_once(":") else {
            return Err(Error);
        };
        if before.is_empty() || !before.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
            return Err(Error);
        }
        if after.is_empty() || !after.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(Error);
        }
        Ok(())
    }
}

#[nutype(sanitize(with = OtherSpelling::clean), validate(regex = "^[ -~]+$"))]
pub struct OtherSpelling(String);

impl OtherSpelling {
    fn clean(s: String) -> String {
        let s = s.trim();
        if s.eq_ignore_ascii_case("INBOX") {
            "INBOX".to_string()
        } else {
            s.to_string()
        }
    }
}

/// `try_from` accepts a number that no variant has.
#[repr(i16)]
pub enum MoreNumbers {
    One = 1,
    Two = 2,
}

impl TryFrom<i16> for MoreNumbers {
    type Error = Error;

    fn try_from(value: i16) -> Result<Self, Error> {
        match value {
            1 => Ok(Self::One),
            2 => Ok(Self::Two),
            3 => Ok(Self::Two),
            _ => Err(Error),
        }
    }
}
