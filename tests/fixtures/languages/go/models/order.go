package models

import (
	"database/sql"
	"database/sql/driver"
)

type OrderStatus string

const (
	OrderStatusNew  OrderStatus = "new"
	OrderStatusPaid OrderStatus = "paid"
)

// sqlc writes this for a column that can be missing.
type NullSize struct {
	Size  Size
	Valid bool
}

type Size string

const (
	SizeSmall = Size("small")
	SizeLarge Size = `large`
)

type Color string

const prefix = "bl"

const (
	Red  Color = "red"
	Blue Color = prefix + "ue"
)

type Level int

const (
	Low Level = iota
	Middle
	High
	_
	Higher
)

type Note string

// Only an example, a note can be any text.
const EmptyNote Note = "none"

type Label string

const LongLabel Label = "long"

type Flags int

const (
	FlagA Flags = 1 << iota
	FlagB
)

type Source int

const (
	Web Source = iota
	App
)

func (s Source) Value() (driver.Value, error) {
	return [...]string{"web", "app"}[s], nil
}

type Kind string

const KindA Kind = "a"

func (k Kind) Value() (driver.Value, error) { return string(k), nil }

// These two columns have no list, so other values are fine.
type Unit string

const (
	Kilogram Unit = "kg"
	Meter    Unit = "m"
)

type Code string

const Unknown Code = "none"

type Order struct {
	ID     int64
	Status OrderStatus
	Size   NullSize
	Color  *Color          `db:"color"`
	Shade  string          `db:"-"`
	Level  sql.Null[Level] `gorm:"not null;column:level"`
	Note   Note
	Label  Label
	Flags  Flags
	Source Source
	Kind   Kind
	Unit   Unit
	Code   Code
}

// Paint is a number in Go, and SQL has the text.
type Paint int

const (
	Red Paint = iota
	Blue
)

func (p Paint) String() string {
	return [...]string{"red", "blue"}[p]
}
