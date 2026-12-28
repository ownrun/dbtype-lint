#!/bin/sh
# Ask Go, Rust, Java and Node which probes the types accept, and write their answers down. Only needed
# after a change to the files here.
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

# Every public way to make a type. Cargo gets `regex` and `nutype`.
mkdir -p "$work/rust/src"
python3 -I - "$work/rust/src/main.rs" <<'PY'
import json, re, sys
code = open("rules.rs").read()
calls = {}
for ty in re.findall(r"^pub enum (\w+)", code, re.M):
    calls[ty] = f'show("{ty}", TEXTS, |v| [{ty}::InReview, {ty}::First].iter().map(written).find(|one| one == v));'
for ty, field, held in re.findall(r"^pub struct (\w+)(?:\(| \{\s*(\w+): )(\w+)", code, re.M):
    kind = "text" if held in ("String", "Length") else "number"
    nutype = re.search(rf"#\[nutype\([^\n]*\n+pub struct {ty}\(", code)
    body = re.split(rf"pub struct {ty}\b", code)[1].split("\npub struct ")[0]
    makers = re.findall(r"pub fn (\w+)\((?:mut )?\w+: ([&\w]+)\) -> (\w+)", body) or [("try_from", "i32" if kind == "number" else "&str", "Result")]
    if "FromStr" in body:
        makers = [("from_str", "&str", "Result")]
    name, takes, gives = makers[0]
    if nutype:
        gives = "Result" if "validate" in nutype[0] else "Self"
        name, takes = ("try_new" if gives == "Result" else "new"), held
    given = {"String": "v.to_string()", "&str": "v", "i32": "v", "u8": "u8::try_from(v).ok()?", "Length": "Length::new(v.to_string()).ok()?"}[takes]
    if name == "try_from" and kind == "text":
        given = "v.to_string()"
    made = f"{ty}::{name}({given})" + {"Result": ".ok()?", "Option": "?", "Self": ""}[gives]
    inner = "into_inner()" if nutype else "0.0" if held == "Length" else field or "0"
    calls[ty] = f'show("{ty}", {"TEXTS" if kind == "text" else "NUMBERS"}, |v| Some(({made}).{inner}.to_string()));'
probes = [json.loads(line) for line in open("probes.txt")]
texts = ", ".join('"' + "".join(f"\\u{{{ord(c):x}}}" for c in p) + '"' for p in probes if isinstance(p, str))
numbers = ", ".join(str(p) for p in probes if isinstance(p, int) and abs(p) < 2**31)
large = sum(isinstance(p, int) and abs(p) >= 2**31 for p in probes)
open(sys.argv[1], "w").write("#![allow(dead_code, unused_parens)]\n" + code + """
const TEXTS: &[&str] = &[%s];
const NUMBERS: &[i32] = &[%s];
fn show<T: Copy + ToString>(name: &str, all: &[T], make: impl Fn(T) -> Option<String>) {
    let made: Vec<_> = all.iter().filter_map(|one| make(*one)).collect();
    let answers: String = all.iter().map(|one| if made.contains(&one.to_string()) { '1' } else { '0' }).collect();
    println!("{name} {answers}{}", if std::mem::size_of::<T>() == 4 { "0".repeat(%d) } else { String::new() });
}
/// The text that `sqlx` sends to PostgreSQL.
fn written<'q, T: sqlx::Encode<'q, sqlx::Postgres>>(value: &T) -> String {
    let mut sent = sqlx::postgres::PgArgumentBuffer::default();
    let _ = value.encode_by_ref(&mut sent).unwrap();
    String::from_utf8(sent.to_vec()).unwrap()
}
fn main() {
%s
}
""" % (texts, numbers, large, "\n".join(calls[ty] for ty in sorted(calls))))
PY
printf '[package]\nname = "rules"\nversion = "0.0.0"\nedition = "2024"\n[dependencies]\nregex = "1"\nsqlx = { version = "0.8", default-features = false, features = ["derive", "postgres"] }\nnutype = { version = "0.6", features = ["regex"] }\n' > "$work/rust/Cargo.toml"
cargo run --quiet --manifest-path "$work/rust/Cargo.toml" > rust.answers

# The package `validator`, one field at a time.
mkdir -p "$work/tags"
cp tags.go "$work/tags/"
cat > "$work/tags/main.go" <<'GO'
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"strings"

	"github.com/go-playground/validator/v10"
)

func main() {
	file, _ := os.Open(os.Args[1])
	var probes []any
	for lines := bufio.NewScanner(file); lines.Scan(); {
		var probe any
		if err := json.Unmarshal(lines.Bytes(), &probe); err != nil {
			panic(err)
		}
		probes = append(probes, probe)
	}
	check := validator.New()
	for _, field := range reflect.VisibleFields(reflect.TypeOf(Tags{})) {
		rule := field.Tag.Get("validate") + field.Tag.Get("binding")
		answers := ""
		for _, probe := range probes {
			number, isNumber := probe.(float64)
			if isNumber != (field.Type.Kind() == reflect.Int32) {
				continue
			}
			value := probe
			if isNumber {
				if value = int32(number); float64(int32(number)) != number {
					answers += "0"
					continue
				}
			}
			if check.Var(value, rule) == nil {
				answers += "1"
			} else {
				answers += "0"
			}
		}
		fmt.Println("Tags."+field.Name, strings.TrimSpace(answers))
	}
}
GO
(cd "$work/tags" && go mod init tags && go get github.com/go-playground/validator/v10@v10.26.0) 2> "$work/tags.log" || { cat "$work/tags.log"; exit 1; }
probes=$PWD/probes.txt
(cd "$work/tags" && go run . "$probes") > tags.answers

# Hibernate Validator, one field at a time. Its files and those that it needs are in JAVA_LIB.
cp Rules.java "$work"
cat > "$work/Main.java" <<'JAVA'
import jakarta.validation.Validation;
import java.nio.file.*;
import java.util.*;

public class Main {
    static String text(String line) {
        var found = new StringBuilder();
        for (int at = 1; at < line.length() - 1; at++) {
            char c = line.charAt(at);
            if (c != '\\') { found.append(c); continue; }
            c = line.charAt(++at);
            switch (c) {
                case 'n' -> found.append('\n');
                case 'r' -> found.append('\r');
                case 't' -> found.append('\t');
                case 'f' -> found.append('\f');
                case 'b' -> found.append('\b');
                case 'u' -> { found.append((char) Integer.parseInt(line.substring(at + 1, at + 5), 16)); at += 4; }
                default -> found.append(c);
            }
        }
        return found.toString();
    }

    public static void main(String[] arguments) throws Exception {
        var check = Validation.buildDefaultValidatorFactory().getValidator();
        var probes = Files.readAllLines(Path.of(arguments[0]));
        for (var field : Rules.class.getDeclaredFields()) {
            if (java.lang.reflect.Modifier.isStatic(field.getModifiers())) continue;
            boolean isNumber = field.getType() == int.class;
            var answers = new StringBuilder();
            for (var probe : probes) {
                if (probe.startsWith("\"") == isNumber) continue;
                Object value = isNumber ? null : text(probe);
                if (isNumber) {
                    var number = new java.math.BigInteger(probe);
                    if (number.bitLength() > 31) { answers.append('0'); continue; }
                    value = number.intValue();
                }
                answers.append(check.validateValue(Rules.class, field.getName(), value).isEmpty() ? '1' : '0');
            }
            System.out.println("Rules." + field.getName() + " " + answers);
        }
    }
}
JAVA
javac -cp "$JAVA_LIB/*" -d "$work/java" "$work/Rules.java" "$work/Main.java"
java -cp "$work/java:$JAVA_LIB/*" Main probes.txt 2> /dev/null > java.answers

# Java and Kotlin themselves, one class at a time. The compiler `kotlinc` is in PATH.
cp Checks.java Checks.kt "$work"
cat > "$work/Ask.java" <<'JAVA'
import java.nio.file.*;
import java.util.*;

public class Ask {
    /** The value that the class keeps, or nothing if it refuses. */
    static Object made(Class<?> own, Class<?> type, Object value) throws Exception {
        try {
            for (var method : own.getDeclaredMethods()) {
                // A `value class` of Kotlin has no object of its own.
                if (method.getName().equals("constructor-impl")) return method.invoke(null, value);
            }
            var maker = own.getDeclaredConstructor(type);
            maker.setAccessible(true);
            var field = own.getDeclaredField("value");
            field.setAccessible(true);
            return field.get(maker.newInstance(value));
        } catch (java.lang.reflect.InvocationTargetException refused) {
            return null;
        }
    }

    public static void main(String[] arguments) throws Exception {
        var probes = Files.readAllLines(Path.of(arguments[0]));
        for (var name : Arrays.asList(arguments).subList(1, arguments.length)) {
            var own = Class.forName(name);
            var type = own.getDeclaredField("value").getType();
            var made = new HashSet<Object>();
            var values = new ArrayList<Object>();
            for (var probe : probes) {
                if (probe.startsWith("\"") == (type == int.class)) continue;
                Object value = null;
                if (type != int.class) value = Main.text(probe);
                else if (new java.math.BigInteger(probe).bitLength() < 32) value = Integer.parseInt(probe);
                values.add(value);
                if (value != null) made.add(made(own, type, value));
            }
            made.remove(null);
            var answers = new StringBuilder();
            for (var value : values) answers.append(made.contains(value) ? '1' : '0');
            System.out.println(name + " " + answers);
        }
    }
}
JAVA
javac -cp "$work/java:$JAVA_LIB/*" -d "$work/java" "$work/Checks.java" "$work/Ask.java"
kotlinc "$work/Checks.kt" -include-runtime -d "$work/checks.jar" 2> "$work/kotlin.log" || { cat "$work/kotlin.log"; exit 1; }
ask() { java -cp "$work/java:$work/checks.jar" Ask probes.txt $(sed -nE 's/^(data |value |final )*(class|record) ([A-Za-z]+).*/\3/p' "$1"); }
ask Checks.java > checks.java.answers
ask Checks.kt > checks.kt.answers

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

# zod, one field at a time.
cat > "$work/rows.cjs" <<'JS'
const fs = require("node:fs");
const ts = require("typescript");
const { z } = require("zod");
const code = fs.readFileSync("rows.ts", "utf8").replace(/^import .*$/m, "");
const own = {};
new Function("z", "exports", ts.transpile(code, { module: ts.ModuleKind.CommonJS }))(z, own);
const { shape } = own.rowSchema;
const probes = fs.readFileSync("probes.txt", "utf8").trim().split("\n").map((line) => JSON.parse(line));
for (const [name, field] of Object.entries(shape)) {
  const kind = ["amount", "partHalf"].includes(name) ? "number" : "string";
  const answers = probes.filter((probe) => typeof probe === kind).map((probe) => (field.safeParse(probe).success ? 1 : 0));
  console.log(`Row["${name}"] ${answers.join("")}`);
}
JS
node "$work/rows.cjs" > rows.answers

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
