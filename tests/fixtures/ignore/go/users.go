package users

func hidden(db *sql.DB) {
	db.Query("SELECT id FROM users WHERE a1 = 1") // dbtype-lint: ignore unknown-column
	// dbtype-lint: ignore unknown-column, null-comparison: another service adds it
	db.Query(`
		SELECT id
		FROM users
		WHERE a2 = 1 AND state = NULL`)
}

func shown(db *sql.DB) {
	db.Query("SELECT id FROM users WHERE a3 = 1")

	// dbtype-lint: ignore null-comparison
	db.Query("SELECT id FROM users WHERE a4 = 1")

	// dbtype-lint: ignore this one
	db.Query("SELECT id FROM users WHERE id = 1")
}

func unsure(db *sql.DB) {
	db.Query("SELECT id FROM users WHERE a5 = 1 AND a6 = 1")
	part := "SELECT 1 FROM users WHERE users.id = orders.id"
	log(part)
}
