package models

import "time"

type VisitItem struct {
	ID int64 `bun:"id"`
	Guest
	Room
}

func (VisitItem) TableName() string { return "visits" }

// From a `JOIN`, with all times of the other table.
type Guest struct {
	Name string `bun:"name"`
	Times
}

type Times struct {
	CreatedAt time.Time  `bun:"created_at"`
	UpdatedAt time.Time  `bun:"updated_at"`
	DeletedAt *time.Time `bun:"deleted_at"`
}

// From a `JOIN` too: `visits` has no floor, and `state` is the one of the room.
type Room struct {
	Floor string `bun:"floor,scanonly"`
	State Wrong  `bun:"state,scanonly"`
}
