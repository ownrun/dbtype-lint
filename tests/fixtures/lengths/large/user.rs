#[derive(sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub code: Code,
    pub name: Name,
}

pub struct Code(String);

impl Code {
    pub fn new(text: String) -> Result<Self, Error> {
        if text.chars().count() > 10_485_760 {
            return Err(Error::TooLong);
        }
        Ok(Self(text))
    }
}

pub struct Name(String);

impl Name {
    pub fn new(text: String) -> Result<Self, Error> {
        if !text.starts_with('a') && text.chars().count() > 10_485_760 {
            return Err(Error::TooLong);
        }
        Ok(Self(text))
    }
}
