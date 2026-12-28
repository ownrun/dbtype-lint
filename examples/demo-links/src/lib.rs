#[derive(sqlx::FromRow)]
pub struct Email {
    pub id: i64,
    pub reason: String,
    pub language: String,
    pub body: String,
}

pub enum EmailReason {
    Welcome,
    Receipt,
    Reminder,
}

impl EmailReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Receipt => "receipt",
            Self::Reminder => "reminder",
        }
    }
}

pub enum Language {
    En,
    De,
}

impl Language {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
        }
    }
}
