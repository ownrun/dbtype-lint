package users

func wrong(db *sql.DB, id int) {
	db.Query("SELECT id FROM users WHERE a1 = ?", id)
	db.Query("SELECT id FROM users WHERE id IN (?, ?) AND a2 = ? LIMIT ?", id, id, id, id)
	db.Query("SELECT id FROM users " + "WHERE a3 = $1", id)
	db.Query("SELECT id " +
		"FROM users " +
		"WHERE a4 = $1", id)
	db.Query(fmt.Sprintf("SELECT id FROM users WHERE a5 = %d", id))
	db.Query(fmt.Sprintf("SELECT id FROM users WHERE a6 BETWEEN %d AND %d LIMIT %d", id, id, id))
	db.Query(fmt.Sprintf("SELECT id FROM users WHERE name = '%s' AND a7 = 1", id))
	db.Query("SELECT id FROM users WHERE id>? AND id<>? AND a8=? AND id<=?", id, id, id, id)
	db.Query("INSERT INTO users (id, state) VALUES (?, 'gone')", id)
}

func right(db *sql.DB, id int) {
	db.Query("SELECT id FROM users WHERE tags ? 'new' AND name = ?", id)
	db.Query(fmt.Sprintf("SELECT id FROM users WHERE name = '%s'", id))
	// Each of these can be more than a value.
	db.Query(fmt.Sprintf("SELECT id, %s FROM users ORDER BY b1", id))
	db.Query(fmt.Sprintf("SELECT id FROM users %s WHERE b2 = 1", id))
	db.Query(fmt.Sprintf("SELECT id FROM users WHERE id = %s.id AND b3 = 1", id))
	db.Query(fmt.Sprintf("INSERT INTO users (id, name, state) VALUES (%s, NULL)", id))
	db.Query("SELECT id FROM " + table + " WHERE b4 = 1")
	db.Query("SELECT id FROM users WHERE " + "b5 = 1" + rest)
	db.Query("SELECT id FROM others WHERE b6 = 1")
	log("Select a user from the list (or not)")
}
