fn users(id: i64) {
    query(&format!("SELECT id FROM users WHERE a1 = {}", id));
    query(&format!("SELECT id FROM users WHERE a2 = {id} LIMIT {limit:?}"));
    query(&format!("SELECT {COLUMNS} FROM users ORDER BY b1"));
    query(&format!("SELECT id FROM {table} WHERE b2 = 1"));
}
