const MAX_NAME: u64 = 20;
static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[a-z]+$").unwrap());

#[derive(sqlx::FromRow, Validate)]
pub struct User {
    pub id: i64,
    #[validate(length(min = 2, max = 20, message = "wrong length"))]
    pub code: String,
    #[validate(length(max = "MAX_NAME"))]
    pub name: Option<String>,
    #[validate(regex(path = *SLUG))]
    pub slug: String,
    #[validate(range(min = 0))]
    pub age: i32,
    #[validate(range(min = 1), range(max = 5))]
    pub level: i32,
    #[validate(email, length(max = 50))]
    pub email: String,
}

/// The body of a request is no row.
#[derive(Deserialize, Validate)]
pub struct Team {
    #[validate(length(max = 99))]
    pub code: String,
}
