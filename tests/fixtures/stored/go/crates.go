package store

import "fmt"

// Each of these always fails.
const (
	typo      = `SELECT id, code FROM crates WHERE wieght > $1`
	alias     = "SELECT p.id, p.weigth FROM crates p JOIN orders o ON o.id = p.id"
	parameter = `SELECT id FROM crates WHERE code = $1 AND weight = weightLimit`
	update    = "UPDATE crates SET code = $1, colour = $2 WHERE id = $3"
	insert    = "INSERT INTO crates (code, note) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET code = $1"
)

// These do not, or nobody can tell.
const (
	fine     = "SELECT code, weight * 2 AS twice, ctid FROM crates WHERE note IS NULL ORDER BY twice"
	row      = "SELECT p, count(*) AS total FROM crates p GROUP BY p HAVING count(*) > 1 ORDER BY total"
	filled   = "INSERT INTO crates (code, weight) VALUES ($1, $2)"
	trigger  = "INSERT INTO stamped (id, code) VALUES ($1, $2)"
	ignored  = "WITH made AS (SELECT 1 AS size) SELECT size, code FROM made, crates"
	argument = "SELECT id FROM crates WHERE created_at > make_interval(secs => $1) AND code = @wanted"
	foreign  = "SELECT id, street, city FROM crates"
	joined   = "SELECT code, label FROM crates " + "JOIN labels USING (code)"
	own      = "INSERT INTO built (id, code) VALUES ($1, $2)"
	later    = "SELECT id, height FROM crates"
	unknown  = "SELECT id, shape FROM nowhere"
)

var changed = fmt.Sprintf("SELECT id, extra FROM crates %s", "JOIN extras USING (id)")
