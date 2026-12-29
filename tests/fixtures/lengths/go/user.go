package users

type Status string

const (
	New        Status = "new"
	InProgress Status = "in_progress"
)

type User struct {
	ID     int64  `db:"id"`
	Code   string `db:"code" validate:"max=30"`
	Name   string `db:"name" validate:"max=20"`
	Status Status `db:"status"`
	Title  string `db:"title" validate:"min=1"`
	Email  string `db:"email" validate:"email,max=50"`
	Nick   string `db:"nick"`
	Note   string `db:"note" validate:"max=500"`
}
