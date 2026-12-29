package other

import "example.com/app/models"

type Contact struct {
	Contact models.Wrong `db:"contact"`
}
