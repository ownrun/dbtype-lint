#!/bin/sh
# Asks real databases which probes a column with each rule takes, and writes their answers down.
# `!`: the linter does not judge this rule. `~`: it does not know that this collation ignores spaces at
# the end, or characters that nobody can see.
# Usage: PGHOST=<socket folder> PGUSER=<user> MYSQL_SOCKET=<socket> MARIADB_SOCKET=<socket>
#   COCKROACH_URL=postgresql://root@127.0.0.1:26257/defaultdb ./run.sh
set -eu
cd "$(dirname "$0")"
exec python3 -I - <<'PY'
import json, os, re, sqlite3, subprocess

probes = [json.loads(line) for line in open("../checks/probes.txt")]
texts = [probe for probe in probes if isinstance(probe, str)]
numbers = [probe for probe in probes if isinstance(probe, int)]


def ask(database, literal, run):
    rules = [line.rstrip("\n").removeprefix("! ").removeprefix("~ ") for line in open(f"{database}.txt")]
    statements = []
    for index, rule in enumerate(rules):
        mine = numbers if re.match(r"\w*int|bool", rule, re.I) else texts
        statements.append(f"CREATE TABLE t{index} (id integer, v {rule})")
        statements += [f"INSERT INTO t{index} VALUES ({id}, {literal(probe)})" for id, probe in enumerate(mine)]
    shown = [f"SELECT {index}, id, {as_hex[database]} FROM t{index}" for index in range(len(rules))]
    kept = set(run(statements, shown))
    with open(f"{database}.answers", "w") as file:
        for index, rule in enumerate(rules):
            mine = numbers if re.match(r"\w*int|bool", rule, re.I) else texts
            answers = [(str(index), str(id), str(probe).encode().hex()) in kept for id, probe in enumerate(mine)]
            file.write("".join("1" if answer else "0" for answer in answers) + "\n")


as_hex = {
    "postgres": "encode(convert_to(v::text, 'UTF8'), 'hex')",
    "mysql": "lower(hex(convert(cast(v as char) using utf8mb4)))",
    "sqlite": "lower(hex(v))",
}
as_hex |= {"mariadb": as_hex["mysql"], "cockroach": as_hex["postgres"]}


def client(command):
    def run(statements, shown):
        text = ";\n".join(statements + ["SELECT 'answers'"] + shown) + ";\n"
        found = subprocess.run(command, input=text, capture_output=True, text=True)
        errors = [line for line in found.stderr.splitlines() if re.search("syntax|CREATE|does ?n.t exist", line)]
        assert not errors, errors[:3]
        lines = found.stdout.split("answers\n")[1].splitlines()
        return [tuple(re.split(r"[\t|]", line)) for line in lines]
    return run


def sqlite(statements, shown):
    database = sqlite3.connect(":memory:")
    for statement in statements:
        try:
            database.execute(statement)
        except sqlite3.IntegrityError:
            pass
    return [tuple(map(str, row)) for select in shown for row in database.execute(select)]


def quoted(form):
    return lambda probe: str(probe) if isinstance(probe, int) else form % probe.encode().hex()


os.system("psql -q -d postgres -c 'DROP DATABASE IF EXISTS dbtype_lint_rules' -c 'CREATE DATABASE dbtype_lint_rules'")
ask("postgres", quoted("convert_from('\\x%s', 'UTF8')"), client(["psql", "-qtA", "-d", "dbtype_lint_rules"]))
mysql = ["mysql", "--no-defaults", "-uroot", "--socket=" + os.environ["MYSQL_SOCKET"], "--default-character-set=utf8mb4"]
subprocess.run(mysql + ["-e", "DROP DATABASE IF EXISTS dbtype_lint_rules; CREATE DATABASE dbtype_lint_rules"], check=True)
ask("mysql", quoted("convert(x'%s' using utf8mb4)"), client(mysql + ["--force", "-N", "-r", "dbtype_lint_rules"]))
maria = ["mariadb"] + mysql[1:3] + ["--socket=" + os.environ["MARIADB_SOCKET"]] + mysql[4:]
subprocess.run(maria + ["-e", "DROP DATABASE IF EXISTS dbtype_lint_rules; CREATE DATABASE dbtype_lint_rules"], check=True)
ask("mariadb", quoted("convert(x'%s' using utf8mb4)"), client(maria + ["--force", "-N", "-r", "dbtype_lint_rules"]))
url = os.environ["COCKROACH_URL"]
create = ["DROP DATABASE IF EXISTS dbtype_lint_rules CASCADE", "CREATE DATABASE dbtype_lint_rules"]
subprocess.run(["psql", "-q", url, "-c", create[0], "-c", create[1]], check=True)
url = url.rsplit("/", 1)[0] + "/dbtype_lint_rules"
ask("cockroach", quoted("convert_from('\\x%s', 'UTF8')"), client(["psql", "-qtA", url]))
ask("sqlite", quoted("cast(x'%s' as text)"), sqlite)
PY
