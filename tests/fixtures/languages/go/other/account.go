package other

import "example.com/shop/models"

type Role string

const (
	Admin  Role = "admin"
	Member Role = "member"
	Guest  Role = "guest"
)

type Tier int

const (
	One Tier = iota + 1
	Two
	NumTiers
)

type Account struct {
	ID       int64
	RoleName Role
	Plan     string
	State    models.State
	Theme    []string
	Tier     Tier
}

func (*Account) TableName() string { return "user_accounts" }
