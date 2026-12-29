pub struct NewOrder {
    pub role: String,
}

#[derive(Queryable)]
#[diesel(table_name = orders)]
pub struct OrderForm {
    pub role: String,
}

#[derive(Queryable)]
#[diesel(table_name = orders)]
pub struct Order {
    pub id: i64,
    pub role: Role,
    pub title: Title,
    pub body: Body,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Role {
    Admin,
    Member,
}

#[derive(strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum OrderStatus {
    New,
    Paid,
}

pub struct Title(String);

impl Title {
    pub fn new(text: String) -> Self {
        Self(text)
    }
}

/// Only to know that it has a rule took minutes.
#[derive(Deserialize)]
pub struct Body(String);

impl Body {
    pub fn new(text: String) -> Result<Self, String> {
        if text.chars().count() > 300_000 {
            return Err("too long".into());
        }
        Ok(Self(text))
    }
}
