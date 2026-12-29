#[derive(sqlx::FromRow, Validate)]
pub struct User {
    pub id: i64,
    #[validate(length(max = 30))]
    pub code: String,
    #[validate(length(max = 20))]
    pub name: String,
    #[validate(regex(path = *SLUG))]
    pub slug: String,
    pub status: Status,
    #[validate(length(min = 1))]
    pub title: String,
    #[validate(email, length(max = 50))]
    pub email: String,
    pub nick: String,
    #[validate(length(max = 500))]
    pub note: String,
}

static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[a-z]{1,40}$").unwrap());

#[derive(sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    New,
    InProgress,
}
