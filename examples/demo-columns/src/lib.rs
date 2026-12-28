#[derive(sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub username: Username,
    pub status: Status,
}

pub struct Username(String);

impl Username {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if !(3..=20).contains(&value.chars().count()) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    Active,
    Banned,
    Deleted,
}
