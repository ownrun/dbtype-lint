package models

import "example.com/app/shared"

type Order struct {
	Audit
	*shared.Meta
	Customer
	Left
	Right
	ID     int64  `db:"id"`
	Mode   Mode   `db:"mode"`
	Author Person `gorm:"embedded;embeddedPrefix:author_"`
}

type Invoice struct {
	Audit
	ID int64 `db:"id"`
}

type Audit struct {
	*Audit
	Deep
	CreatedBy string `db:"created_by"`
	Mode      Status `db:"mode"`
}

type Deep struct {
	Status Status `db:"status"`
}

type Customer struct {
	Kind Kind `db:"kind"`
}

type Left struct {
	Level Level `db:"level"`
}

type Right struct {
	Level Level `db:"level"`
}

type Person struct {
	Role Role
}

type Status string

const (
	StatusNew  Status = "new"
	StatusPaid Status = "paid"
)

type Kind string

const (
	KindBig   Kind = "big"
	KindSmall Kind = "small"
)

type Level string

const (
	LevelLow  Level = "low"
	LevelHigh Level = "high"
)

type Mode string

const (
	ModeSlow Mode = "slow"
	ModeFast Mode = "fast"
)

type Role string

const (
	RoleAdmin  Role = "admin"
	RoleMember Role = "member"
)
