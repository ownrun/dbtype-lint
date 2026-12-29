interface Queries {
  @SqlQuery("SELECT id FROM users WHERE tags.id = :id")
  Long wrong(long id);

  @SqlQuery("SELECT id FROM users WHERE users.id = :id")
  Long right(long id);

  // Only a part: another query has `tags` around it.
  String PART = "SELECT 1 FROM users WHERE users.id = tags.id";
}
