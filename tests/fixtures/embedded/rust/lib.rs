#[derive(FromRow)]
pub struct Order {
    pub id: i64,
    pub mode: Mode,
    #[sqlx(flatten)]
    pub audit: Audit,
    #[sqlx(flatten)]
    pub meta: Option<Meta>,
    #[sqlx(flatten)]
    pub customer: Customer,
    #[sqlx(flatten)]
    pub left: Left,
    #[sqlx(flatten)]
    pub right: Right,
}

#[derive(FromRow)]
pub struct Invoice {
    pub id: i64,
    #[sqlx(flatten)]
    pub audit: Audit,
}

#[derive(FromRow)]
pub struct Audit {
    pub created_by: String,
    pub mode: Status,
    #[sqlx(flatten)]
    pub deep: Deep,
}

#[derive(FromRow)]
pub struct Deep {
    pub status: Status,
}

#[derive(FromRow)]
pub struct Meta {
    pub source: String,
    pub origin: Origin,
}

#[derive(FromRow)]
pub struct Customer {
    pub kind: Kind,
}

#[derive(FromRow)]
pub struct Left {
    pub level: Level,
}

#[derive(FromRow)]
pub struct Right {
    pub level: Level,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    New,
    Paid,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Origin {
    Web,
    App,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    Big,
    Small,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Level {
    Low,
    High,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Mode {
    Slow,
    Fast,
}
