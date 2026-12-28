//! The types as they are after the migrations in `steps`.

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Mood {
    Happy,
    Calm,
    Sad,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Size {
    Small,
    Large,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum State {
    Open,
    Closed,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Pet {
    Cat,
    Dog,
    Bird,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Fruit {
    Apple,
    Pear,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Tool {
    Saw,
    Axe,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Role {
    User,
    Admin,
    Guest,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Plan {
    Free,
    Paid,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Color {
    Red,
    Blue,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Level {
    One,
    Two,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    New,
    Done,
    Failed,
    Late,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Height {
    Low,
    High,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Depth {
    Flat,
    Deep,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Width {
    Thin,
    Wide,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Lid {
    On,
    Off,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Word {
    New,
    Old,
}

pub struct Code(String);

impl Code {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if value.len() != 3 || !value.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct Person {
    pub role: Role,
    pub tariff: Plan,
    pub color: Color,
    pub level_2: Level,
}

pub struct Job {
    pub status: Status,
}

pub struct Shelf {
    pub height: Height,
    pub depth: Depth,
    pub width: Width,
}

pub struct Box {
    pub lid: Lid,
}

pub struct Tag {
    pub word: Word,
}
