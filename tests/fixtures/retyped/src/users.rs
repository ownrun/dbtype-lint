#[derive(sqlx::FromRow)]
pub struct User {
    pub id: i32,
    pub size: i32,
    pub age: i32,
    pub total: i32,
    pub same: i32,
    pub status: Status,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    New,
    Old,
}
