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
)
