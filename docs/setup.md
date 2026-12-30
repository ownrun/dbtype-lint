# Set up

[Get the program](../README.md#start) first.

## Which SQL to give

| You have | Do |
| --- | --- |
| Migrations in SQL | `--migrations migrations` |
| A file with all tables | `--sql schema.sql` |
| Migrations in code, such as Alembic, Django or SeaORM, or only a database | Write the tables to a file first, then `--sql schema.sql` |

These commands write the tables to a file:

```sh
pg_dump --schema-only shop > schema.sql     # PostgreSQL
mysqldump --no-data shop > schema.sql       # MySQL
mariadb-dump --no-data shop > schema.sql    # MariaDB
sqlite3 shop.db .schema > schema.sql        # SQLite
```

For Django, the files of `manage.py sqlmigrate` work too.

`--sql`, `--migrations` and the options for languages take several files or folders.

## GitHub Actions

The [README](../README.md#start) has the step to copy.

| Input | Meaning |
| --- | --- |
| `sql` or `migrations` | The SQL files or folders |
| `rust`, `go`, `typescript`, `java`, `kotlin` or `python` | The code. Give one of them |
| `database` | `mysql`, `sqlite`, `mariadb` or `cockroach` |
| `known` | [A file with old findings](#start-with-an-old-project) |
| `ignore` | [Rules to turn off](findings.md#turn-off-a-finding) |
| `since` | [Check the order of a change](databases.md#the-order-of-a-change). It also needs `fetch-depth: 0` in `actions/checkout` |

- Write spaces between several paths.
- GitHub shows up to ten findings at their lines, and the log has all of them. If you run the program in a step of your
  own, `--github` does the same.
- For a release, or the commit of one, the action downloads the program for Linux or macOS. In all other cases it builds
  the program, and the runner needs Rust.

## Start with an old project

An old project can have many findings at first. Fix the `differ` lines, as they are real differences. Then put the
columns that have no type, or one that cannot be compared, into a file:

```sh
dbtype-lint --sql db/types.sql --rust shop |
  sed -nE 's/^(unnamed:|not checked: cannot compare) ([^ :]*).*/\2/p' > db/known.txt
dbtype-lint --sql db/types.sql --rust shop --known db/known.txt
```

These columns do not fail any more, and new ones do.

- A line also hides the [findings about the field](findings.md#fields-and-columns), such as NULL.
- It does not hide different values, or an SQL type that is `missing` in the code.
- When a column gets its type, the linter asks you to delete its line.
- Lines that start with `#` are comments.

## Name the type of a column

Often the field is only a `String`, and other code turns it into an enum. Then write the type into the same file:

```
emails.body
emails.reason = EmailReason
```

`emails.body` may go without a type. `emails.reason` is compared with `EmailReason`, and must fit.

- Write the name of the type without its path. If no type or several types have it, the column is `not checked`, and
  the run fails.
- The line counts more than the fields. It also helps if several structs fit and do not agree.
- An SQL type with another name than its type in the code gets a line too: `sort_type_enum = SortType`.

[demo-links](../examples/demo-links) shows it.
