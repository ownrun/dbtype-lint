#[derive(sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub size: i32,
    pub age: i16,
}
