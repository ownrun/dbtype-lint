#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    Open,
    Waiting,
    Closed,
}

pub struct Priority(u8);

impl Priority {
    pub fn new(value: u8) -> Result<Self, String> {
        if !(1..=5).contains(&value) {
            return Err("a priority is from 1 to 5".to_owned());
        }
        Ok(Self(value))
    }
}

pub struct Ticket {
    pub status: Status,
    pub priority: Priority,
}
