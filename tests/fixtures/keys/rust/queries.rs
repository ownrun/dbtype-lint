async fn run(db: &Db) {
    query!("SELECT id FROM users WHERE tags.id = $1", 1).execute(db).await;
    query("SELECT id FROM users WHERE users.id = $1").bind(1);
    // Parts, and SQL that the running code fills in.
    query(concat!("SELECT id FROM users WHERE ", "tags.id = 1"));
    query(concat!("SELECT id FROM users WHERE tags.id = 1", rest!()));
    query_as!(User, "SELECT id FROM users WHERE tags.id = 1" + $rest);
    query(&format!("SELECT id FROM users {join} WHERE tags.id = 1"));
    builder.push("SELECT 1 FROM users WHERE tags.id = 1");
}
