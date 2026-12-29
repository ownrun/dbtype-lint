class Users {
  void find(Jdbc db, long id) {
    db.query("SELECT id " + "FROM users " + "WHERE a1 = ?", id);
    db.query("SELECT id " + COLUMNS + "FROM users WHERE b1 = ?", id);
  }
}
