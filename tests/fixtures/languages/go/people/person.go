package people

import (
	"errors"
	"regexp"
	"strings"
	"unicode/utf8"

	money "example.com/shop/billing"
)

var ErrInvalid = errors.New("invalid")

var handlePattern = regexp.MustCompile(`^[a-z][a-z0-9_]{2,9}$`)

type Handle string

func NewHandle(s string) (Handle, error) {
	if !handlePattern.MatchString(s) {
		return "", ErrInvalid
	}
	return Handle(s), nil
}

// It counts bytes, the database counts characters.
type Nick struct{ value string }

func ParseNick(s string) (Nick, error) {
	s = strings.TrimSpace(s)
	if len(s) > 20 {
		return Nick{}, ErrInvalid
	}
	return Nick{value: s}, nil
}

type Motto string

func (m Motto) Validate() error {
	if n := utf8.RuneCountInString(string(m)); n < 1 || n > 50 {
		return ErrInvalid
	}
	return nil
}

type years int16

type Age years

func (a Age) Valid() bool { return a >= 0 && a <= 150 }

type Digest [32]byte

type State string

func (s State) IsValid() bool { return s == "on" || s == "off" }

type Zip string

// The linter does not know this check.
func NewZip(s string) (Zip, error) {
	if utf8.RuneCountInString(s) != 5 || strings.Count(s, " ") > 0 {
		return "", ErrInvalid
	}
	return Zip(s), nil
}

type Phone string

func NewPhone(s string) (Phone, error) {
	s, err := normalize(s)
	return Phone(s), err
}

type Person struct {
	Handle Handle       `db:"handle"`
	Nick   *Nick        `db:"nick"`
	Motto  Motto        `db:"motto"`
	Age    Age          `db:"age"`
	Digest Digest       `db:"digest"`
	Plan   money.Plan   `db:"plan"`
	State  State        `db:"state"`
	Zip    Zip          `db:"zip"`
	Phone  Phone        `db:"phone"`
}

func (Person) TableName() string { return "people" }
