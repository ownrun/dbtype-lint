//! The structs hold plain texts, and other code turns them into these types.

pub struct Letter {
    pub reason: String,
    pub size: String,
    pub title: String,
}

pub enum Reason {
    Welcome,
    Receipt,
    Reminder,
}

impl Reason {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Receipt => "receipt",
            Self::Reminder => "reminder",
        }
    }
}

#[derive(strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum PaperSize {
    Small,
    Large,
}

pub struct Title(String);

impl Title {
    pub fn new(value: String) -> Result<Self, TooLong> {
        if value.chars().count() > 12 {
            return Err(TooLong);
        }
        Ok(Self(value))
    }
}

pub enum Tone {
    Warm,
    Cold,
}

impl Tone {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Warm => "warm",
            Self::Cold => "cold",
        }
    }
}

impl ToSql for Tone {
    fn to_sql(&self, out: &mut Output) -> Result {
        out.write(if matches!(self, Self::Warm) { "w" } else { "c" })
    }
}

pub mod old {
    pub struct Twice(u8);
}

pub mod new {
    pub struct Twice(u8);
}
