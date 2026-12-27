pub struct Stock(u16);

pub struct Digest([u8; 32]);

#[nutype(validate(not_empty, len_char_max = 9))]
pub struct Code(String);

pub struct Name(String);

impl Name {
    pub fn new(s: &str) -> Result<Self, NameError> {
        if s.is_empty() || !s.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(NameError);
        }
        Ok(Self(s.to_owned()))
    }
}

#[repr(i16)]
pub enum Version {
    Old = 1,
    New = 2,
}

impl TryFrom<i16> for Version {
    type Error = VersionError;

    fn try_from(value: i16) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Old),
            2 => Ok(Self::New),
            _ => Err(VersionError),
        }
    }
}

/// Another file has a type of this name. The one next to the struct is meant.
#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Level {
    Low,
    High,
}

pub struct Part {
    pub stock: Option<Stock>,
    pub digest: Digest,
    pub code: Code,
    pub name: Name,
    pub version: Version,
    pub level: Level,
    pub tags: Vec<Code>,
    pub owner: Code,
}
