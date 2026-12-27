pub struct Username(String);

impl Username {
    pub fn new(s: &str) -> Result<Self, UsernameError> {
        if s.len() < 3 || s.len() > 30 {
            return Err(UsernameError);
        }
        Ok(Self(s.to_owned()))
    }
}

pub struct User {
    pub id: i64,
    pub username: Username,
    pub status: Status,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    Active,
    Banned,
    Deleted,
}
