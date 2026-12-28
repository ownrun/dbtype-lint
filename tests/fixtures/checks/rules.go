// Package main has one type for every kind of check that the linter reads. Types whose name starts
// with Part have a check that it cannot read, and must say so. It must not judge those with Not.
package main

import (
	"errors"
	"fmt"
	"regexp"
	"slices"
	"strings"
	"unicode"
	"unicode/utf8"
)

var ErrBad = errors.New("bad")

const most = 5
const letters = "abc"

type Code string

var codePattern = regexp.MustCompile(`^[A-Z][0-9]{2,4}$`)

func NewCode(s string) (Code, error) {
	if !codePattern.MatchString(s) {
		return "", fmt.Errorf("bad code %q", s)
	}
	return Code(s), nil
}

type Slug struct{ value string }

func ParseSlug(raw string) (*Slug, error) {
	value := strings.ToLower(strings.TrimSpace(raw))
	count := utf8.RuneCountInString(value)
	if count == 0 || count > most {
		return nil, ErrBad
	}
	for _, r := range value {
		if (r < 'a' || r > 'z') && !unicode.IsDigit(r) && r != '-' {
			return nil, ErrBad
		}
	}
	return &Slug{value: value}, nil
}

type Upper string

func NewUpper(s string) (Upper, error) {
	s = strings.ToUpper(s)
	return Upper(s), nil
}

type Trimmed string

func NewTrimmed(s string) (Trimmed, error) {
	if strings.TrimSpace(s) != s {
		return "", ErrBad
	}
	return Trimmed(s), nil
}

type Blank string

func (n Blank) Validate() error {
	if strings.TrimSpace(string(n)) == "" {
		return ErrBad
	}
	return nil
}

type BlankLength string

func (n BlankLength) Valid() bool { return len(strings.TrimSpace(string(n))) > 0 }

// ASCII only, so bytes are characters.
type Bytes string

func NewBytes(s string) (Bytes, error) {
	if len(s) > 3 || !regexp.MustCompile("^[[:alpha:]_]*$").MatchString(s) {
		return "", ErrBad
	}
	return Bytes(s), nil
}

type PartBytes string

func NewPartBytes(s string) (PartBytes, error) {
	if n := len(s); n < 2 || n > 4 {
		return "", ErrBad
	}
	return PartBytes(s), nil
}

type Filled string

func NewFilled(s string) (Filled, bool) {
	if len(s) == 0 {
		return "", false
	}
	return Filled(s), true
}

type Runes string

func NewRunes(s string) (Runes, error) {
	if 2 <= len([]rune(s)) && len([]rune(s)) < 4 {
		return Runes(s), nil
	}
	return "", ErrBad
}

type Status string

const (
	StatusA Status = "a"
	StatusB Status = "abc"
	StatusC Status = "A12"
)

func (s Status) IsValid() bool {
	switch s {
	case StatusA, StatusB:
		return true
	default:
		return false
	}
}

type Named string

func ParseNamed(s string) (Named, error) {
	switch strings.ToLower(s) {
	case "a":
		return Named("abc"), nil
	case "b", "abc":
		return "b", nil
	}
	return "", fmt.Errorf("unknown")
}

type Mapped string

var allowed = map[Mapped]bool{"a": true, letters: true}
var present = map[string]struct{}{"a": {}, "-": {}}

func (m Mapped) Valid() bool { return allowed[m] }

type Keyed string

func NewKeyed(s string) (Keyed, error) {
	if _, ok := present[s]; !ok {
		return "", ErrBad
	}
	return Keyed(s), nil
}

type Sliced string

var some = []string{"a", "b", letters}

func NewSliced(s string) (Sliced, error) {
	if !slices.Contains(some, s) || slices.Contains([]string{"b"}, s) {
		return "", ErrBad
	}
	return Sliced(s), nil
}

type Pieces string

func NewPieces(s string) (Pieces, error) {
	if !strings.HasPrefix(s, "a") || strings.HasSuffix(s, "-") || strings.Contains(s, "bb") {
		return "", ErrBad
	}
	if strings.ContainsAny(s, "_ ") || strings.ContainsRune(s, 'z') {
		return "", ErrBad
	}
	return Pieces(s), nil
}

type Followed string

func hasRoom(s string) bool { return utf8.RuneCountInString(s) <= 3 }

func checkFollowed(s string) error {
	if !hasRoom(s) {
		return ErrBad
	}
	if s == "a" {
		return &fail{}
	}
	return nil
}

type fail struct{}

func (*fail) Error() string { return "" }

func NewFollowed(s string) (Followed, error) {
	if err := checkFollowed(s); err != nil {
		return "", err
	}
	return Followed(s), nil
}

type Checked string

func (c Checked) IsValid() bool { return c != "" && c != "b" }

func ParseChecked(s string) (Checked, error) {
	c := Checked(s)
	if c.IsValid() {
		return c, nil
	}
	return "", ErrBad
}

type Two string

func TwoFromShort(s string) (Two, error) {
	if utf8.RuneCountInString(s) > 1 {
		return "", ErrBad
	}
	return Two(s), nil
}

func TwoFromLetters(s string) (Two, error) {
	if s != letters {
		return "", ErrBad
	}
	return Two(s), nil
}

type Classes string

func NewClasses(s string) (Classes, error) {
	for _, r := range s {
		if unicode.IsUpper(r) || unicode.IsControl(r) {
			return "", ErrBad
		}
		if !unicode.IsLetter(r) && !unicode.IsNumber(r) && !unicode.IsSpace(r) {
			return "", ErrBad
		}
	}
	return Classes(s), nil
}

type Escapes string

func NewEscapes(s string) (Escapes, error) {
	if !regexp.MustCompile(`^(?:[\w\-.]+|\s|\p{Greek}+|\d\D)$`).MatchString(s) {
		return "", ErrBad
	}
	return Escapes(s), nil
}

type AnyCase string

func NewAnyCase(s string) (AnyCase, error) {
	if !regexp.MustCompile(`(?i)^k.?$`).MatchString(s) {
		return "", ErrBad
	}
	return AnyCase(s), nil
}

type Nested string

func NewNested(s string) (Nested, error) {
	if s != "" {
		if utf8.RuneCountInString(s) > 3 {
			return "", ErrBad
		} else if s == "b" {
			return "", ErrBad
		}
	}
	switch {
	case s == "a", s == "-":
		return "", ErrBad
	}
	return Nested(s), nil
}

type PartUnknown string

func NewPartUnknown(s string) (PartUnknown, error) {
	if utf8.RuneCountInString(s) > 3 {
		return "", ErrBad
	}
	if strings.Count(s, "b") > 0 {
		return "", ErrBad
	}
	return PartUnknown(s), nil
}

type PartLoop string

func NewPartLoop(s string) (PartLoop, error) {
	for i := 0; i < len(s); i++ {
		mustBeSmall(s)
	}
	if s == "a" {
		return "", ErrBad
	}
	return PartLoop(s), nil
}

func mustBeSmall(s string) {}

type Level int

func NewLevel(n int) (Level, error) {
	if n < 0 || 100 < n || n == 7 {
		return 0, ErrBad
	}
	return Level(n), nil
}

type Small int8

func NewSmall(n int) (Small, error) {
	if n >= -5 && n <= 100 {
		return Small(n), nil
	}
	return 0, ErrBad
}

type Ranked int

const (
	Low Ranked = iota
	Middle
	High
)

func (r Ranked) Valid() bool { return r >= Low && r <= High }

type NotCleanedLater string

func NewNotCleanedLater(s string) (NotCleanedLater, error) {
	if utf8.RuneCountInString(s) < 3 {
		return "", ErrBad
	}
	return NotCleanedLater(strings.TrimSpace(s)), nil
}

type NotAlways string

func NewNotAlways(s string) (NotAlways, error) {
	if strings.HasPrefix(s, " ") {
		s = strings.TrimSpace(s)
	}
	return NotAlways(s), nil
}

type NotCut int8

func NewNotCut(n int) (NotCut, error) {
	if n < 0 {
		return 0, ErrBad
	}
	return NotCut(n), nil
}

type PartRead string

func NewPartRead(s string) (PartRead, error) {
	for i := range s {
		if s[i] == 'b' {
			return "", ErrBad
		}
	}
	return PartRead(s), nil
}

type NotOther string

func NewNotOther(s string) (NotOther, error) {
	return NotOther(s + "a"), nil
}

type NotSwapped string

func NewNotSwapped(s string) (NotSwapped, error) {
	old := s
	if s = strings.TrimSpace(s); s == "" {
		return "", ErrBad
	}
	return NotSwapped(old), nil
}

type NotReplaced string

func NewNotReplaced(s string) (NotReplaced, error) {
	s = strings.ReplaceAll(s, "a", "b")
	return NotReplaced(s), nil
}

type NotFallen string

func NewNotFallen(s string) (NotFallen, error) {
	switch s {
	case "a":
		fallthrough
	case "b":
		return "", ErrBad
	}
	return NotFallen(s), nil
}

// The check is about a clean copy, and the text is stored as it came.
type PartCopy string

func isClean(s string) bool {
	s = strings.TrimSpace(s)
	return s != "" && s != "a"
}

func (p PartCopy) Validate() (err error) {
	if !isClean(string(p)) && p != "b" {
		return errors.New("bad")
	}
	return nil
}

type NotReset string

func NewNotReset(s string) (NotReset, error) {
	ok := s != "a"
	if len(s) > 100 {
		ok = true
	}
	if !ok || strings.Count(s, "b") > 1 {
		return "", ErrBad
	}
	return NotReset(s), nil
}

type Word string

type PartReparsed string

func parseWord(s string) (Word, error) {
	if s == "abc" || s == "a" {
		return "b", nil
	}
	return "", ErrBad
}

func NewPartReparsed(s string) (PartReparsed, error) {
	if _, err := parseWord(s); err != nil {
		return "", fail{}.wrap()
	}
	return PartReparsed(s), nil
}

func (fail) wrap() error { return ErrBad }

type Again string

func AgainFrom(s string) (Again, error) {
	return NewAgain(s)
}

func NewAgain(s string) (Again, error) {
	text := string(s)
	count := len([]rune(text))
	tooLong := count > 2
	if (tooLong) || (0 == count) {
		return *new(Again), ErrBad
	}
	return Again(text), nil
}

type Panics string

func NewPanics(s string) (Panics, bool) {
	switch n := utf8.RuneCountInString(s); {
	case n > 4:
		return "", false
	case s == "\t", s == "\n":
		return "", false
	}
	return Panics(s), true
}

type Letters string

func (l Letters) Valid() bool {
	for _, r := range l {
		if !(unicode.IsLower(r) || 'A' <= r && r <= 'C' || strings.ContainsRune("-_", r) || r == 0x20) {
			return false
		}
	}
	return true
}

type Sets string

func NewSets(s string) (Sets, error) {
	if !regexp.MustCompile(`^(?:[]a]|[\W&&]|\S\W|[[]|\x41\d*)$`).MatchString(s) {
		return "", ErrBad
	}
	return Sets(s), nil
}

type PartPattern string

func NewPartPattern(s string) (PartPattern, error) {
	if s == "a" || !regexp.MustCompile(`(?m)^[a-z]*$`).MatchString(s) {
		return "", ErrBad
	}
	return PartPattern(s), nil
}

type PartHuge uint8

func NewPartHuge(n uint8) (PartHuge, error) {
	if n%2 == 1 && n != 3 {
		return 0, ErrBad
	}
	return PartHuge(n), nil
}

type Fourth int

const third, fourth = 3, (2 * 3) - 2

func (f Fourth) Valid() bool { return f != third && (fourth+2) > f && !(f == 1) }
