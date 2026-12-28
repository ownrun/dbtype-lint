package store

// The package `validator` checks these fields.
type TaggedOrder struct {
	State string `db:"state" validate:"required,oneof=new done"`
	Kind  string `db:"kind" validate:"oneof=a b c"`
	// Only `required`, which is no rule about the values.
	Size string `db:"size" validate:"required"`
	Note string `db:"note" validate:"max=20"`
}
