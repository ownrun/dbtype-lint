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
