#[derive(sqlx::FromRow)]
pub struct Order {
    pub id: i64,
    pub note: String,
    pub color: String,
    pub nickname: String,
    pub amount: i32,
    pub small: i64,
    pub shipped_at: DateTime<Utc>,
    pub filled: String,
}

/// Nothing reads it from the database.
pub struct Parcel {
    pub note: String,
}

#[derive(Queryable, Selectable)]
#[diesel(table_name = parcels)]
pub struct Row {
    pub id: i64,
    pub note: Option<String>,
    pub gone: i64,
    pub weight: String,
    #[diesel(embed)]
    pub owner: Owner,
}

/// Diesel fills it by the position, so the names do not matter.
#[derive(Queryable)]
#[diesel(table_name = parcels)]
pub struct Loaded {
    pub id: i64,
    pub remark: Option<String>,
}

#[derive(Insertable)]
#[diesel(table_name = parcels)]
pub struct NewParcel {
    pub note: String,
}

#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(column_name = "mail")]
    pub email: String,
}

pub async fn queries(db: &Db) {
    query("SELECT COALESCE(nickname, '') AS nickname FROM orders").fetch(db);
    query("SELECT id FROM orders WHERE status = 'cancelled'").fetch(db);
    query("SELECT id FROM orders o JOIN users u ON u.id = o.owner_id WHERE o.status IN ('new', 'done')").fetch(db);
    query("UPDATE orders SET status = 'sent' WHERE id = $1 AND status <> ''").fetch(db);
    query!(
        r#"
        INSERT INTO orders (id, status) VALUES ($1, 'created')
        ON CONFLICT (id) DO UPDATE SET status = 'again'
        "#
    );
    query("SELECT CASE status WHEN 'lost' THEN 1 ELSE 0 END FROM orders").fetch(db);
    // Not clear: another source of columns, a table that is not known, and no SQL.
    query("WITH orders AS (SELECT 'x' AS status) SELECT * FROM orders WHERE status = 'x'").fetch(db);
    query("SELECT 1 FROM orders, others WHERE status = 'x'").fetch(db);
    query("Update the status = 'x' of it").fetch(db);
    query("SELECT id FROM orders WHERE status = 'paid' AND note = 'anything'").fetch(db);
}

#[cfg(test)]
mod tests {
    const REFUSED: &str = "UPDATE orders SET status = 'refused'";
}
