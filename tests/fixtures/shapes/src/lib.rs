#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Switch {
    On,
    Off,
}

pub struct ShortName(String);

impl ShortName {
    pub fn new(s: &str) -> Result<Self, ShortNameError> {
        if s.len() > 9 {
            return Err(ShortNameError);
        }
        Ok(Self(s.to_owned()))
    }
}

#[derive(sqlx::FromRow)]
pub struct Category {
    pub state: Option<Switch>,
    #[sqlx(rename = "kind")]
    pub sort: Option<crate::Switch>,
    pub r#type: Switch,
    /// Counts bytes, so SQL accepts more texts.
    pub short_name: Option<ShortName>,
}

pub struct Box {
    pub state: Switch,
}

#[derive(Queryable)]
#[diesel(table_name = crate::schema::log_entries, check_for_backend(diesel::pg::Pg))]
pub struct Line {
    pub state: Switch,
    #[diesel(column_name = level)]
    pub severity: Switch,
}

/// Another insert with the same type.
#[derive(Insertable)]
#[diesel(table_name = log_entries)]
pub struct NewLine<'a> {
    pub state: &'a Switch,
}

/// Only has the name of the table. Diesel says that others are its rows.
pub struct LogEntry {
    pub state: String,
}

#[table_name = "old_logs"]
pub struct OldLine {
    #[column_name = "state"]
    pub was: Option<Switch>,
}

/// One function checks bytes, the other one only allows ASCII texts.
pub struct WordText(String);

impl WordText {
    pub fn new(s: &str) -> Result<Self, WordError> {
        if s.len() > 9 {
            return Err(WordError);
        }
        Ok(Self(s.to_owned()))
    }

    pub fn ascii(s: &str) -> Result<Self, WordError> {
        if s.chars().count() > 9 || !s.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(WordError);
        }
        Ok(Self(s.to_owned()))
    }
}

pub struct Word {
    pub word: WordText,
}
