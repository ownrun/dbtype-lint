package a

type Webhook struct {
	ID          int64  `db:"id"`
	OrderStatus string `db:"order_status" validate:"oneof=new paid"`
}
