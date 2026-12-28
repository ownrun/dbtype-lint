#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    New,
    Paid,
    Sent,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Size {
    Small,
    Large,
}

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Color {
    Red,
    Blue,
}

pub struct Order {
    pub status: Status,
    pub size: Size,
    pub color: Color,
    pub is_paid: bool,
}
