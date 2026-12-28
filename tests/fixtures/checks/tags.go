package main

// Tags of the package `validator`. `run.sh` asks that package which values pass.
// `Part...`: the linter cannot read a check, so it may only accept more.
type Tags struct {
	OneOf      string `db:"a" validate:"required,oneof=a ab c"`
	Optional   string `db:"b" validate:"omitempty,oneof=a b"`
	Sizes      string `db:"c" validate:"min=2,max=3"`
	Maybe      string `db:"d" validate:"omitempty,min=2"`
	Late       string `db:"e" validate:"max=2,omitempty,min=2"`
	Exact      string `db:"f" validate:"len=2"`
	Above      string `db:"g" validate:"gt=1,lt=4"`
	Equal      string `db:"h" validate:"eq=ab"`
	Other      string `db:"i" validate:"ne=ab"`
	Alpha      string `db:"j" validate:"alpha"`
	AlphaNum   string `db:"k" validate:"alphanum,max=3"`
	Number     string `db:"l" validate:"number"`
	Numeric    string `db:"m" validate:"numeric"`
	Hex        string `db:"n" validate:"hexadecimal"`
	Start      string `db:"o" validate:"startswith=a,endswith=c"`
	Holds      string `db:"p" validate:"contains=b"`
	Bound      string `db:"q" binding:"required,max=2"`
	Amount     int32  `db:"r" validate:"min=0,max=100"`
	Least      int32  `db:"s" validate:"gte=1,lt=100"`
	Sizes2     int32  `db:"t" validate:"omitempty,oneof=5 7 100"`
	Needed     int32  `db:"u" validate:"required,ne=1"`
	PartEmail  string `db:"v" validate:"required,email"`
	PartEither string `db:"w" validate:"alpha|number"`
	PartComma  string `db:"x" validate:"min=1,excludesall=0x2C"`
	PartQuoted string `db:"y" validate:"min=1,oneof='a b' c"`
	PartUpper  string `db:"z" validate:"uppercase"`
}
