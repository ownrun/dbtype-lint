single_line!(Title, TitleError);

macro_rules! single_line {
    ($ty:ident, $error:ident) => {
        impl $ty {
            fn validate(s: &str) -> Result<(), $error> {
                let count = s.chars().count();
                if count > Self::MAX || s.is_empty() || s.chars().any(char::is_control) {
                    return Err($error);
                }
                Ok(())
            }
        }
    };
}

#[nutype(sanitize(trim), validate(with = Title::validate, error = TitleError))]
pub struct Title(String);

impl Title {
    const MAX: usize = 20;
}

#[nutype(validate(with = StoreName::validate, error = StoreNameError))]
pub struct StoreName(String);

impl StoreName {
    const RESERVED: &[&str] = &["inline"];

    fn validate(s: &str) -> Result<(), StoreNameError> {
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return Err(StoreNameError::Empty);
        };
        if !first.is_ascii_lowercase() {
            return Err(StoreNameError::Start);
        }
        if !chars.all(|c| matches!(c, 'a'..='z' | '0'..='9') || c == '_') {
            return Err(StoreNameError::Characters);
        }
        if s.len() > 32 {
            return Err(StoreNameError::TooLong);
        }
        if Self::RESERVED.contains(&s) {
            return Err(StoreNameError::Reserved);
        }
        Ok(())
    }
}

/// Only the standard library.
pub struct OrderCode(String);

impl std::str::FromStr for OrderCode {
    type Err = OrderCodeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return Err(OrderCodeError);
        };
        if !first.is_ascii_uppercase() || !chars.all(|c| c.is_ascii_digit()) || s.len() > 5 {
            return Err(OrderCodeError);
        }
        Ok(Self(s.to_owned()))
    }
}

#[strum(serialize_all = "snake_case")]
pub enum Role {
    Read,
    ReadWrite,
}

#[sqlx(rename_all = "kebab-case")]
pub enum Mood {
    VeryHappy,
    Sad,
}

/// No SQL type has this name, so nothing is compared.
pub struct Unrelated(u8);

#[nutype(validate(greater = 0), derive(Debug))]
pub struct Positive(i64);

const LAST_PAGE: i32 = 100;

#[nutype(validate(greater_or_equal = -1, less_or_equal = LAST_PAGE))]
pub struct PageNo(i32);

pub struct MessageId(std::num::NonZeroU32);

pub struct Digest([u8; Digest::LENGTH]);

impl Digest {
    const LENGTH: usize = 32;
}

#[nutype(validate(with = Sealed::validate, error = SealedError))]
pub struct Sealed(Vec<u8>);

impl Sealed {
    const FORMAT: u8 = 2;

    fn validate(bytes: &[u8]) -> Result<(), SealedError> {
        if bytes.len() < 9 || bytes.first() != Some(&Self::FORMAT) {
            return Err(SealedError);
        }
        Ok(())
    }
}

#[nutype(validate(with = FieldKey::validate, error = FieldKeyError))]
pub struct FieldKey(String);

impl FieldKey {
    fn validate(key: &str) -> Result<(), FieldKeyError> {
        if key.trim().is_empty() || key.chars().any(char::is_control) {
            return Err(FieldKeyError);
        }
        Ok(())
    }
}

static SKU: LazyLock<Regex> = LazyLock::new(|| Regex::new("^([A-Z]{2}|X)-[0-9]+$").unwrap());

pub struct Sku(String);

impl FromStr for Sku {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        ensure!(SKU.is_match(s), "not a sku");
        Ok(Self(s.to_owned()))
    }
}

#[nutype(validate(predicate = |s| s.is_empty() || s.chars().all(|c| c.is_ascii_lowercase())))]
pub struct MaybeWord(String);

/// A newtype around another one keeps its rule.
pub struct Link(Url);

impl From<Url> for Link {
    fn from(url: Url) -> Self {
        Self(url)
    }
}

pub struct Url(String);

impl Url {
    pub fn new(s: &str) -> Option<Self> {
        (s.starts_with("https://") && !s.contains(' ')).then(|| Self(s.to_owned()))
    }
}

/// The clean-up runs before the checks.
pub struct Host(String);

impl Host {
    pub fn new(raw: &str) -> Result<Self, Error> {
        let host = raw.trim().to_ascii_lowercase();
        if host.is_empty() || host.len() > 63 {
            return Err(Error);
        }
        if !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
            return Err(Error);
        }
        Ok(Self(host))
    }
}

pub struct Percent(i16);

impl TryFrom<i16> for Percent {
    type Error = Error;

    fn try_from(value: i16) -> Result<Self, Error> {
        if !(0..=100).contains(&value) || value == 13 {
            return Err(Error);
        }
        Ok(Self(value))
    }
}

#[nutype(validate(with = Website::validate, error = Error))]
pub struct Website(String);

impl Website {
    fn validate(s: &str) -> Result<(), Error> {
        if s.is_empty() || s.chars().count() > 200 {
            return Err(Error);
        }
        let url = parse(s).map_err(|_| Error)?;
        if url.scheme() == "ftp" {
            return Err(Error);
        }
        Ok(())
    }
}

/// Diesel writes to the database, `serde` only to JSON.
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "full", derive(DbEnum))]
#[cfg_attr(feature = "full", DbValueStyle = "verbatim")]
pub enum FollowState {
    Accepted,
    ApprovalRequired,
}

/// Without a style, `DbEnum` uses snake case.
#[derive(Debug, diesel_derive_enum::DbEnum)]
pub enum SortType {
    MostRecent,
    Top,
}

#[derive(DbEnum)]
#[db_enum(value_style = "SCREAMING_SNAKE_CASE")]
pub enum OldSort {
    MostRecent,
    #[db_enum(rename = "best")]
    Top,
}

/// Without a style, `sqlx` keeps the name.
#[derive(Debug, sqlx::Type)]
pub enum PlainName {
    ReadWrite,
}

/// Two libraries that agree.
#[serde(rename_all = "snake_case")]
pub enum Event {
    LogIn,
    LogOut,
}

impl Event {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LogIn => "log_in",
            Self::LogOut => "log_out",
        }
    }
}

#[nutype(sanitize(trim, lowercase), validate(with = MediaType::check, error = Error))]
pub struct MediaType(String);

impl MediaType {
    fn check(s: &str) -> Result<(), Error> {
        if s.chars().count() > 40 {
            return Err(Error);
        }
        let Some((kind, subtype)) = s.split_once('/') else {
            return Err(Error);
        };
        if kind.chars().any(|c| c.is_ascii_digit()) {
            return Err(Error);
        }
        Self::check_part(kind)?;
        Self::check_part(subtype)?;
        Ok(())
    }

    fn check_part(part: &str) -> Result<(), Error> {
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return Err(Error);
        };
        if !(first.is_ascii_lowercase() || first.is_ascii_digit())
            || !chars.all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '+' | '-')
            })
        {
            return Err(Error);
        }
        Ok(())
    }
}

/// Only the domain check cannot be read.
#[nutype(validate(with = Address::check, error = Error))]
pub struct Address(String);

impl Address {
    fn check(s: &str) -> Result<(), Error> {
        if s.chars().any(|c| c.is_control() || c == ' ') {
            return Err(Error);
        }
        let Some((local, domain)) = s.split_once('@') else {
            return Err(Error);
        };
        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            return Err(Error);
        }
        parse_domain(&domain.to_ascii_lowercase()).map_err(|_| Error)
    }
}

#[nutype(sanitize(with = Folder::clean), validate(not_empty))]
pub struct Folder(String);

impl Folder {
    fn clean(s: String) -> String {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("INBOX") {
            "INBOX".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

#[repr(i16)]
pub enum KeyVersion {
    Old = 1,
    New = 2,
}

impl TryFrom<i16> for KeyVersion {
    type Error = Error;

    fn try_from(value: i16) -> Result<Self, Error> {
        match value {
            1 => Ok(Self::Old),
            2 => Ok(Self::New),
            _other => Err(Error),
        }
    }
}
