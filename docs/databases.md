# Databases and migrations

PostgreSQL is the default. For another one, write `--database mysql`, `sqlite`, `mariadb` or `cockroach`.

## Differences that matter

The same SQL can mean something else in another database, and the linter knows these differences:

| | PostgreSQL | MySQL | SQLite |
| --- | --- | --- | --- |
| Lists | `ENUM` types, domains, `CHECK` | `enum('a', 'b')`, `CHECK` | `CHECK` |
| `varchar(3)` | at most 3 characters | at most 3 characters | any length |
| `integer` | 32 bits | 32 bits | 64 bits |
| Patterns | `~`, `LIKE` | `REGEXP`, `LIKE` | `GLOB`, `LIKE` |
| Capitals | count | ignored, unless the collation ends with `_bin` or `_cs` | ignored with `COLLATE NOCASE`, and always by `LIKE` |

- **MariaDB** is like MySQL, with its own patterns and names of rules.
- **CockroachDB** is like PostgreSQL, but `integer` has 64 bits. The output of `SHOW CREATE ALL TABLES` works too.
- **YugabyteDB** has the rules of PostgreSQL. It was not tested with a real server.
- **MySQL before 8.0.16** accepts a `CHECK` but does not enforce it. The linter does not know your version.
- **SQLite** keeps any value in any column, so sizes and kinds of values are not compared.

<details>
<summary>Small print</summary>

- If a database ignores capitals, and the lists of a `CHECK` and of the code differ only in them, the column is
  `not checked`. An `enum` of MySQL is `differ` then. `name <> 'admin'` is `not checked`, as it refuses `Admin` too.
- MySQL can also take `é` for `e` and `ß` for `ss`. That depends on the collation, so if only such letters differ, the
  column is `not checked`.
- In MySQL, `length(name) <= 20` counts bytes, so it is `not checked`.
- In MySQL, `REGEXP '^[a-z]+$'` also accepts a line end after the text. If only that differs, the pair is `partly`.
  With `\\z` for `$` it is a `match`.
- In MySQL and SQLite, a `bool` fits a rule such as `IN (0, 1)`.

</details>

## Migrations

`--migrations` follows the SQL files of a folder, and compares what is there after the last one:

```mermaid
flowchart LR
    one["1_users.sql<br>CREATE TABLE users"] --> two["2_status.sql<br>ADD COLUMN status"] --> three["3_rename.sql<br>RENAME TO state"] --> result["users.state"] --> compare["compared with<br>the code"]
```

- **Order:** the numbers in the names decide, so `V2__a.sql` comes before `V10__b.sql`. Folders of Prisma and Diesel go
  by their names. Files that undo a change, such as `down.sql`, are skipped.
- **Names:** those of sqlx, Diesel, refinery, Flyway and Prisma work.
- **Changes:** types, values of enums, tables, columns, rules and defaults can be added, renamed, changed and dropped.
- **Placeholders:** in `${schema}.orders` or `{{ .Schema }}.orders`, the linter ignores the schema.
- **Scripts:** a `DO` block is followed if it has no condition, or if it only creates what is missing.
- **Unclear changes:** if a script runs only under a condition, or a statement cannot be read, the tables and
  columns in it are `not checked`. The rest is compared.

The linter does not follow functions that change tables, or columns from `CREATE TABLE ... AS`. It prints a `left out`
line for each.

## The order of a change

A migration and the new code do not arrive at the same moment. `--since` compares with an earlier version in git, and
says what fails in between:

```sh
dbtype-lint --migrations migrations --rust shop --since origin/main
```

```
order: run the migration before the new code: in origin/main, orders.status refuses "sent", which Status allows
```

```mermaid
flowchart LR
    subgraph good ["Safe: the migration first"]
        direction LR
        a1["The database<br>allows sent"] --> a2["The new code<br>writes sent"]
    end
    subgraph bad ["Fails: the code first"]
        direction LR
        b1["The new code<br>writes sent"] --> b2["The database<br>refuses it"]
    end
    style good fill:none,stroke:#1a7f37
    style bad fill:none,stroke:#cf222e
```

- If the database takes a value away, the old code has to stop first, and the linter says that.
- If a change needs both, as a renamed column does, no order is safe. That is a finding, and the run fails.
- A new `NOT NULL` column without a default counts too, as an `INSERT` in the old code leaves it out.
