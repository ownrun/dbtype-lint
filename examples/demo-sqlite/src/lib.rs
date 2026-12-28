#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    Text,
    List,
    Image,
}

pub struct Slug(String);

impl Slug {
    pub fn new(value: String) -> Result<Self, String> {
        if value.is_empty() {
            return Err("a slug cannot be empty".to_owned());
        }
        if !value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err("a slug has small letters, digits and `_`".to_owned());
        }
        Ok(Self(value))
    }
}

pub struct Note {
    pub slug: Slug,
    pub kind: Kind,
}
