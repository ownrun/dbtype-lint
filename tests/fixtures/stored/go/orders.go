package store

import "time"

type Order struct {
	ID        int64     `db:"id"`
	Note      string    `db:"note"`
	Color     string    `db:"color"`
	Nickname  *string   `db:"nickname"`
	Amount    int32     `db:"amount"`
	Small     int       `db:"small"`
	ShippedAt time.Time `db:"shipped_at"`
}

type Stored struct {
	Note string `gorm:"column:note"`
	Gone string `gorm:"column:gone"`
}

func (Stored) TableName() string { return "orders" }

const lost = `
	SELECT id
	FROM orders
	WHERE status = 'lost'`

var sent = "UPDATE orders SET status = 'sent'"
