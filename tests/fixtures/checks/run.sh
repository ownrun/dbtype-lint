#!/bin/sh
# Ask Go and Node which probes the types accept, and write their answers down. Only needed after a
# change to the files here.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Every function that makes a type, or else its method.
python3 -I - "$work/main.go" <<'PY'
import json, re, sys
code = open("rules.go").read()
calls = []
made = set()
for name, param, ty, last in re.findall(r"func (\w+)\(\w+ (string|int|uint8)\) \(\*?(\w+), (error|bool)\)", code):
    made.add(ty)
    ok = "last == nil" if last == "error" else "last"
    kind = "text" if param == "string" else "number"
    shown = "made.value" if f"type {ty} struct" in code else "made"
    calls.append(f'{kind}("{ty}", func(v {param}) (any, bool) {{ made, last := {name}(v); if {ok} {{ return {shown}, true }}; return nil, false }})')
for ty, name, last in re.findall(r"func \(\w+ (\w+)\) (\w+)\(\) \(?(?:\w+ )?(error|bool)", code):
    if ty in made: continue
    is_number = re.search(rf"type {ty} u?int", code)
    kind, param = ("number", "int") if is_number else ("text", "string")
    ok = " == nil" if last == "error" else ""
    calls.append(f'{kind}("{ty}", func(v {param}) (any, bool) {{ return v, {ty}(v).{name}(){ok} }})')
probes = [json.loads(line) for line in open("probes.txt")]
texts = ", ".join('"' + "".join(f"\\U{ord(c):08x}" for c in p) + '"' for p in probes if isinstance(p, str))
numbers = ", ".join(str(p) for p in probes if isinstance(p, int))
open(sys.argv[1], "w").write('''package main
import ("fmt"; "strings")
var texts = []string{%s}
var numbers = []int{%s}
var answers = map[string]map[string]bool{}
func add(ty string, made any) { if answers[ty] == nil { answers[ty] = map[string]bool{} }; answers[ty][fmt.Sprint(made)] = true }
func text(ty string, read func(string) (any, bool)) { for _, v := range texts { if made, ok := read(v); ok { add(ty, made) } } }
func number[N int | uint8](ty string, read func(N) (any, bool)) { for _, n := range numbers { v := N(n); if int(v) != n { continue }; if made, ok := read(v); ok { add(ty, made) } } }
func show(ty string, all []string) { found := ""; for _, v := range all { if answers[ty][v] { found += "1" } else { found += "0" } }; fmt.Println(ty, found) }
func main() {
%s
var shown []string; for _, n := range numbers { shown = append(shown, fmt.Sprint(n)) }
for _, ty := range strings.Fields("%s") { show(ty, texts) }
for _, ty := range strings.Fields("%s") { show(ty, shown) }
}
''' % (texts, numbers, "\n".join(calls), " ".join(sorted({c.split('"')[1] for c in calls if c.startswith("text")})), " ".join(sorted({c.split('"')[1] for c in calls if c.startswith("number")}))))
PY
cp rules.go "$work"
(cd "$work" && printf 'module rules\ngo 1.21\n' > go.mod && GOTOOLCHAIN=local GOFLAGS=-mod=mod go run .) > go.answers

# `zod` and `typescript` come from the folder in NODE_PATH.
cat > "$work/run.cjs" <<'JS'
const fs = require("fs");
const ts = require("typescript");
const code = fs.readFileSync("rules.ts", "utf8");
const names = [...code.matchAll(/^(?:export )?(?:const|function|class) (\w+)/gm)].map((found) => found[1]);
const module_ = ts.transpileModule(code, { compilerOptions: { module: "commonjs", target: "es2022" } });
const all = new Function("require", "exports", `${module_.outputText}\nreturn { ${names} };`)(require, {});
const probes = fs.readFileSync("probes.txt", "utf8").trim().split("\n").map((line) => JSON.parse(line));
// The rules can write to the console, which is not an answer.
const lines = [];
console.log = () => {};
const numbers = new Set(["Level", "PartAmount", "Count", "Below", "Minus", "Zero", "Under"]);
for (const [, ty] of code.matchAll(/^export (?:type|class) (\w+)/gm)) {
  const small = ty[0].toLowerCase() + ty.slice(1);
  const own = all[ty], make = all[`parse${ty}`] ?? all[`to${ty}`], is = all[`is${ty}`], asserts = all[`assert${ty}`], schema = all[`${small}Schema`];
  const read = (value) => {
    const made = own && (own.parse?.(value) ?? own.of?.(value) ?? new own(value));
    if (made) return made.value ?? made.text ?? made.name;
    if (make) return make(value) ?? undefined;
    if (is) return is(value) ? value : undefined;
    if (asserts) return asserts(value) ?? value;
    return schema.parse(value);
  };
  const mine = probes.filter((probe) => typeof probe === (numbers.has(ty) ? "number" : "string"));
  const made = new Set();
  for (const probe of mine) {
    try {
      made.add(read(probe));
    } catch {}
  }
  lines.push(`${ty} ${mine.map((probe) => (made.has(probe) ? "1" : "0")).join("")}\n`);
}
process.stdout.write(lines.join(""));
JS
node "$work/run.cjs" > typescript.answers

# The compiler lists the values of the types in `values.ts`, without `null`.
cat > "$work/values.cjs" <<'JS'
const ts = require("typescript");
const paths = { zod: [require.resolve("zod").replace(/\.c?js$/, ".d.ts")] };
const program = ts.createProgram(["values.ts"], { noEmit: true, strict: true, types: [], paths });
const checker = program.getTypeChecker();
const visit = (node) => {
  if (ts.isEnumDeclaration(node) || (ts.isTypeAliasDeclaration(node) && !node.typeParameters)) {
    const type = checker.getNonNullableType(checker.getTypeAtLocation(node.name));
    const all = type.isUnion() ? type.types : [type];
    const isList = all.every((one) => one.isStringLiteral() || one.isNumberLiteral());
    console.log(node.name.text, isList ? all.map((one) => JSON.stringify(one.value).replace(/ /g, "\\u0020")).join(" ") : "other");
  }
  ts.forEachChild(node, visit);
};
visit(program.getSourceFile("values.ts"));
JS
node "$work/values.cjs" > values.answers
