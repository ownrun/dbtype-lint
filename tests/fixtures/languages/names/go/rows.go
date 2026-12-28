package rows

import (
	"database/sql"

	"github.com/uptrace/bun"
)

type State string

const (
	A State = "a"
	B State = "b"
)

// The first day is 1.
type Day uint8

const (
	Weekday Day = iota + 1
	Weekend
)

type BunThing struct {
	bun.BaseModel `bun:"table:bun_rows,alias:b"`
	Status        State `bun:"state,notnull"`
}

type GormThing struct {
	Type    *State `gorm:"size:5;column:kind"`
	Mood    State  `gorm:"column:mood"`
	Ignored State  `gorm:"-"`
}

func (GormThing) TableName() string { return "gorm_rows" }

type BoilRow struct {
	Status sql.Null[State] "json:\"other\" boil:\"state\""
	IsOn   sql.NullBool    `boil:"is_on"`
	Days   Day             `boil:"days"`
	Hidden State           `db:"-"`
}

// The grammar does not know this.
type Broken struct { What ??? }
