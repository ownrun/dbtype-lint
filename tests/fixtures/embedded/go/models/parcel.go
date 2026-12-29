package models

import (
	"example.com/library/base"
)

type Parcel struct {
	ID int64 `db:"id"`
	Buyer
	Private
	base.Base
	Contact
	Skipped `gorm:"-:all"`
	Box[Status]
	Outer
	Profile
}

// From a `JOIN`: `parcels` has no email.
type Buyer struct {
	Joined Wrong  `db:"joined"`
	Email  string `db:"email"`
	Below
}

// Also from that `JOIN`.
type Below struct {
	Below Wrong `db:"below"`
}

type Private struct {
	hidden Wrong
}

// Not the struct in the folder `other`.
type Contact interface{ Send() }

type Skipped struct {
	Ignored Wrong `db:"ignored"`
}

// It covers the field below `Outer`.
type Box[T any] struct {
	Covered T `db:"covered"`
}

type Outer struct {
	Inner
}

type Inner struct {
	Covered Wrong `db:"covered"`
}

// For `user_profiles`.
type Profile struct {
	Profile Wrong `db:"profile"`
}

// The own field of `Order` says more about `orders.mode`.
type OrderRow struct {
	ID int64 `db:"id"`
	Extra
}

type Extra struct {
	Mode Wrong `db:"mode"`
}

type Item struct {
	ID    int64     `db:"id"`
	State ItemState `db:"state"`
}

type OrderItem struct {
	Item
	Quantity int64 `db:"quantity"`
}

type ItemState string

const (
	ItemActive  ItemState = "active"
	ItemRetired ItemState = "retired"
)

type Wrong string

const WrongX Wrong = "x"
