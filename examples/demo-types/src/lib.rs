static ORDER_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Z][0-9]{5}$").expect("a valid pattern"));

pub struct OrderCode(String);

impl OrderCode {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if !ORDER_CODE.is_match(&value) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

pub struct Nickname(String);

impl Nickname {
    pub fn new(value: String) -> Result<Self, Invalid> {
        if !(3..=20).contains(&value.chars().count()) {
            return Err(Invalid);
        }
        Ok(Self(value))
    }
}

#[derive(sqlx::Type)]
#[sqlx(type_name = "color", rename_all = "lowercase")]
pub enum Color {
    Red,
    Green,
    Blue,
    Purple,
}
