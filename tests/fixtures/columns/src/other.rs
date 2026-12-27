#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Level {
    Low,
}
