#[nutype(validate(with = Name::validate, error = NameError))]
pub struct Name(String);

impl Name {
    fn validate(s: &str) -> Result<(), NameError> {
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return Err(NameError);
        };
        if !first.is_ascii_lowercase()
            || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            || s.len() > 63
        {
            return Err(NameError);
        }
        Ok(())
    }
}

#[strum(serialize_all = "lowercase")]
pub enum Color {
    Red,
    Blue,
}

/// Changes the text on the way in.
pub struct Changing(String);

impl TryFrom<&str> for Changing {
    type Error = ChangingError;

    fn try_from(s: &str) -> Result<Self, Self::Error> {
        if s.is_empty() {
            return Err(ChangingError);
        }
        Ok(Self(s.to_uppercase()))
    }
}

/// Another thing with the same name as an SQL type.
pub struct Reader {
    file: File,
}

pub struct Version(u32);

pub struct KeyBytes([u8; 32]);

#[nutype(validate(with = check_marked, error = MarkedError))]
pub struct Marked(Vec<u8>);

fn check_marked(bytes: &[u8]) -> Result<(), MarkedError> {
    if !(bytes.first() == Some(&3)) {
        return Err(MarkedError);
    }
    Ok(())
}

#[nutype(validate(with = check_long_or_marked, error = MarkedError))]
pub struct LongOrMarked(Vec<u8>);

fn check_long_or_marked(bytes: &[u8]) -> Result<(), MarkedError> {
    if bytes.first() != Some(&2) && bytes.len() < 9 {
        return Err(MarkedError);
    }
    Ok(())
}

pub struct Label(String);

impl Label {
    pub fn new(s: &str) -> Result<Self, LabelError> {
        Ok(Self(s.to_owned()))
    }
}

/// Adds a rule that the linter does not read.
pub struct Checked(i32);

impl Checked {
    pub fn new(value: i32) -> Option<Self> {
        (value % 2 == 1).then_some(Self(value))
    }
}
