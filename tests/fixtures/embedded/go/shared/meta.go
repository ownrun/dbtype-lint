package shared

type Meta struct {
	Source string `db:"source"`
	Origin Origin `db:"origin"`
}

type Origin string

const (
	OriginWeb Origin = "web"
	OriginApp Origin = "app"
)
