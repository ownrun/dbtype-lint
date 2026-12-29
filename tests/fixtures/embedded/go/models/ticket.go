package models

type Ticket struct {
	ID      int64  `bun:"id"`
	Dropped string `bun:"-"`
	Kind    `bun:"size"`
	Tracked
	Joined
	Author Author `bun:"embed:author_"`
	Totals `gorm:"->"`
}

func (Ticket) TableName() string { return "tickets" }

type Tracked struct {
	Nested
	Status  Status `bun:"status"`
	Gone    string `bun:"gone"`
	Counted int64  `bun:"counted,scanonly"`
	Read    string `gorm:"column:read;->"`
	Seen    string `gorm:"column:seen;<-:false"`
}

type Nested struct {
	Dropped Wrong `bun:"dropped"`
	Size    Wrong `bun:"size"`
	Noted
}

// GORM leaves this field out.
type Noted struct {
	Note string `gorm:"-" db:"note"`
}

// Only the key is in `tickets`, so a `JOIN` fills the name.
type Author struct {
	ID   int64  `bun:"id"`
	Name string `bun:"name"`
}

// GORM only reads all of it.
type Totals struct {
	Status  Status `gorm:"column:status"`
	Counted int64  `gorm:"column:total"`
}

// With `db`, a `JOIN` can fill it.
type Joined struct {
	ID    int64  `db:"id"`
	Owner string `db:"owner"`
}
