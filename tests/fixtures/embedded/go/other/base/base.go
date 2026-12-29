package base

import "example.com/app/models"

type Base struct {
	ForeignBase models.Wrong `db:"foreign_base"`
}
