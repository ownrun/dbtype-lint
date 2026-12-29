#[derive(FromRow)]
pub struct Order {
    pub id: i64,
    pub status: String,
    pub size: String,
    pub color: String,
    pub phase: OrderPhase,
    pub note: String,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum OrderStatus {
    New,
    Paid,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum OrderSize {
    S,
    M,
    L,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum OrderPhase {
    Start,
    End,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum ProposalKind {
    Add,
    Drop,
}

mod one {
    #[derive(strum::Display)]
    #[strum(serialize_all = "snake_case")]
    pub enum OrderColor {
        Red,
    }
}

mod two {
    #[derive(strum::Display)]
    #[strum(serialize_all = "snake_case")]
    pub enum OrderColor {
        Red,
        Blue,
    }
}
