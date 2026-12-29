package store

// Each of these always fails, or never finds a row.
const (
	dropped   = "INSERT INTO users (id, email) VALUES ($1, $2) ON CONFLICT (email) DO NOTHING"
	plain     = "INSERT INTO users (id, city) VALUES ($1, $2) ON CONFLICT (city) DO UPDATE SET name = 'a'"
	lower     = "INSERT INTO users (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING"
	partial   = "INSERT INTO users (id, team) VALUES ($1, $2) ON CONFLICT (team) DO NOTHING"
	half      = "INSERT INTO members (team_id, user_id) VALUES ($1, $2) ON CONFLICT (user_id) DO NOTHING"
	replaced  = "INSERT INTO tags (id, label) VALUES ($1, $2) ON CONFLICT (label) DO NOTHING"
	renamed   = "INSERT INTO pages (id, place) VALUES ($1, $2) ON CONFLICT (place) DO NOTHING"
	fewValues = "INSERT INTO tags (id, label, kind) VALUES ($1, $2)"
	isNull    = "SELECT id FROM users WHERE deleted_at = NULL"
	isNotNull = "DELETE FROM users WHERE id = $1 AND NULL <> deleted_at"
	gone      = "SELECT id FROM users WHERE id IN (SELECT id FROM old_jobs)"
	moved     = "DELETE FROM queue WHERE id = $1"
	identity  = "INSERT INTO lines (id, note) VALUES ($1, $2)"
	computed  = "UPDATE lines SET twice = $1 WHERE id = $2"
	noPrice   = "INSERT INTO lines (price, note) VALUES (NULL, $1)"
	otherName = "SELECT * FROM reports WHERE id = $1 AND users.name = $2"
	alias     = "SELECT u.id FROM users u JOIN tags t ON t.id = u.id WHERE users.name = $1"
	joinOn    = "SELECT u.id FROM users u INNER JOIN ON tags t ON t.id = u.id WHERE t.label = $1"
	comma     = "SELECT id, name, FROM users"
	twoAnds   = "SELECT id FROM users WHERE name = $1 AND AND city = $2"
	bracket   = "SELECT id FROM users WHERE id IN ($1, $2, )"
	index     = "INSERT INTO lines (note) VALUES ($1) ON CONFLICT ON CONSTRAINT lines_price DO NOTHING"
)

// These work, or nobody can tell.
const (
	key       = "INSERT INTO users (id, email) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING"
	any       = "INSERT INTO users (id, email) VALUES ($1, $2) ON CONFLICT DO NOTHING"
	condition = "INSERT INTO users (id, team) VALUES ($1, $2) ON CONFLICT (team) WHERE deleted_at IS NULL DO NOTHING"
	turned    = "INSERT INTO members (team_id, user_id) VALUES ($1, $2) ON CONFLICT (user_id, team_id) DO NOTHING"
	both      = "INSERT INTO tags (id, label) VALUES ($1, $2) ON CONFLICT (label, kind) DO NOTHING"
	heading   = "INSERT INTO pages (id, heading) VALUES ($1, $2) ON CONFLICT (heading) DO NOTHING"
	inBlock   = "INSERT INTO prices (id, code) VALUES ($1, $2) ON CONFLICT (code) DO NOTHING"
	twoRows   = "INSERT INTO tags (id, label) VALUES ($1, $2), ($3, $4)"
	setNull   = "UPDATE users SET deleted_at = NULL WHERE id = $1 AND deleted_at IS NOT NULL"
	view      = "SELECT id FROM reports"
	again     = "SELECT id, amount FROM stock"
	with      = "WITH queue AS (SELECT id FROM tasks) SELECT id FROM queue"
	forced    = "INSERT INTO lines (id, note) OVERRIDING SYSTEM VALUE VALUES ($1, $2)"
	byDefault = "INSERT INTO lines (id, number, twice) VALUES (DEFAULT, $1, DEFAULT)"
	noNote    = "UPDATE lines SET note = NULL WHERE id = $1"
	named     = "INSERT INTO lines (note) VALUES ($1) ON CONFLICT ON CONSTRAINT lines_note DO NOTHING"
	sources   = "SELECT s.id, j.value, m.id FROM (SELECT id FROM users) s, json_each($1) j, (users m JOIN tags g ON g.id = m.id)"
	function  = "SELECT unnest.unnest FROM users, unnest(ARRAY[1, 2])"
	inner     = "SELECT u.id FROM users u WHERE EXISTS (SELECT 1 FROM tags WHERE tags.id = u.id)"
	excluded  = "INSERT INTO tags AS g (id, label, kind) VALUES ($1, $2, $3) ON CONFLICT (label, kind) DO UPDATE SET label = excluded.label WHERE g.id > 0"
	words     = `SELECT by, id AS from, id AS "order" FROM old_words WHERE by > 'a' AND id > 1 ORDER BY by, id`
	labels    = "SELECT id AS from FROM users"
	pkey      = "INSERT INTO tags (id) VALUES ($1) ON CONFLICT ON CONSTRAINT tags_pkey DO NOTHING"
)

// The second database has it, so PostgreSQL refuses this one here, and the linter does not.
const second = "SELECT id FROM logs"

// Only the running code knows what these are.
const template = "SELECT u.id FROM users u JOIN {{.Table}} ON true"

var built = "SELECT id FROM users WHERE" + filter + " AND name = $1"

const names = "SELECT id FROM users WHERE name > :from AND name < @order AND city = 'a'"

func run(db *sql.DB) {
	db.Query(otherName, 1, "a")
	db.Query(alias, "a")
	db.Query(sources, "{}")
	db.Query(function)
	db.Query(inner)
	db.Query(excluded, 1, "a", "b")
	db.Query("WITH made AS (INSERT INTO users (id) VALUES ($1) ON CONFLICT (id) DO UPDATE SET name = users.name RETURNING id) SELECT id FROM made", 1)
	// Only a part: `u` is in the query around it.
	const tagged = "SELECT 1 FROM tags t WHERE t.id = u.id"
	db.Query("SELECT u.id FROM users u WHERE EXISTS (" + tagged + ")")
	var query strings.Builder
	query.WriteString("SELECT 1 FROM tags t WHERE t.id = u.id")
}
