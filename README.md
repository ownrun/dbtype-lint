# dbtype-lint

**Finds the places where your database and your code do not agree.**

The same rule is often written twice: once in the database and once in the code. If only one of them changes,
everything still compiles, and it fails when a user does something.

![The database allows active and banned, and the code also has Deleted. dbtype-lint reports it.](docs/images/difference.svg)

dbtype-lint only reads your files. It needs no running database and no changes in your code. If it cannot read
something, it says so.

[Why it is useful](docs/why.md) · [Try a demo](examples) · [Results for 70 public projects](examples#public-projects)

## Start

**1. Get the program,** on Linux or macOS:

```sh
curl -fsSL "https://github.com/ownrun/dbtype-lint/releases/latest/download/dbtype-lint-$(uname -s)-$(uname -m).tar.gz" |
  tar -xz dbtype-lint
sudo mv dbtype-lint /usr/local/bin/
```

On other systems, build it with Rust: `cargo install --locked --git https://github.com/ownrun/dbtype-lint`

**2. Run it** with your SQL and your code:

```sh
dbtype-lint --migrations migrations --rust src
```

| You have | Write |
| --- | --- |
| A folder with SQL migrations | `--migrations migrations` |
| A file with the tables, or the output of `pg_dump --schema-only` | `--sql schema.sql` |
| Another language | `--go`, `--typescript`, `--java`, `--kotlin` or `--python` instead of `--rust` |
| Another database than PostgreSQL | `--database mysql`, `sqlite`, `mariadb` or `cockroach` |

Look at the `differ` lines first: there the database and the code do not agree. An `unnamed` line is a text column
without a type of its own in the code. An old project can have many of them, so
[put them into a file](docs/setup.md#start-with-an-old-project) before step 3. Then only new ones fail.

The exit code is 1 if there is a finding.

**3. Add it to GitHub Actions,** after `actions/checkout`:

```yaml
- uses: ownrun/dbtype-lint@v0.8.14
  with:
    migrations: migrations
    rust: src
```

GitHub then shows the findings at their lines in the pull request.
[Set up](docs/setup.md) has all options.

## What it finds

| Problem | Example |
| --- | --- |
| **Other values** | The enum has `deleted`, and the `CHECK` does not |
| **Other lengths, patterns or numbers** | The database allows 5 characters, and the code 6 |
| **NULL** | `note text` can be NULL, and `note: String` cannot |
| **Missing columns** | A migration dropped a column that the code still has |
| **Broken SQL in the code** | `WHERE status = 'cancelled'`, but the database only knows `canceled` |
| **Wrong order of a change** | The new code needs a migration that has to run first |

[Findings](docs/findings.md) explains each message, and how to turn one off.

## What it reads

| Language | Types and checks | Tables |
| --- | --- | --- |
| Rust | enums, newtypes, nutype, validator | sqlx, Diesel, SeaORM |
| Go | constants, constructors, validator | structs with tags, GORM, Bun |
| TypeScript | unions, enums, zod, class-validator | Drizzle, Prisma, TypeORM, Kysely |
| Java, Kotlin | enums, records, Jakarta Validation | JPA, Exposed |
| Python | enums, `Literal` | SQLAlchemy, SQLModel, Django |

It knows PostgreSQL, MySQL, MariaDB, SQLite and CockroachDB. [Languages](docs/languages.md) and
[Databases](docs/databases.md) have the details and the limits.

## License

[Apache-2.0](LICENSE)
