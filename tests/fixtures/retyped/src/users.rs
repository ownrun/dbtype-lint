#[derive(sqlx::FromRow)]
pub struct User {
    pub id: i32,
    pub size: i32,
    pub total: i32,
    pub same: i32,
    pub small: i32,
    pub mood: Mood,
    pub status: Status,
    pub level: Level,
    pub shade: Level,
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "mood", rename_all = "lowercase")]
pub enum Mood {
    New,
    Old,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    New,
    Old,
}

#[derive(sqlx::FromRow)]
pub struct Note {
    pub id: i32,
    pub size: i32,
}

#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: i32,
    pub size: i32,
}

#[derive(sqlx::FromRow)]
pub struct Team {
    pub id: i32,
    pub size: i32,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Level {
    Low,
    High,
}

#[derive(sqlx::FromRow)]
pub struct Crew {
    pub id: i32,
    pub size: i32,
}

#[derive(sqlx::FromRow)]
pub struct Pet {
    pub id: i32,
    pub age: i32,
}
