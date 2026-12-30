# dbtype-lint

**Check that your database and your code accept the same values.** It reads the SQL of PostgreSQL,
MySQL, SQLite, MariaDB and CockroachDB, and types in Rust, Go,
TypeScript, Java, Kotlin and Python.

A server often checks a value in its code, and the database checks it again. When the two rules
differ, the database refuses values that the code accepted, or allows values that it never would.
dbtype-lint reads both sources and shows every difference. It needs no running database and no
changes in your code.

```
differ: shop.order_code and OrderCode accept different values
 --> db/types.sql:1:15
  |
1 | CREATE DOMAIN shop.order_code AS text CHECK (VALUE ~ '^[A-Z][0-9]{4}$');
  |               ^^^^^^^^^^^^^^^ the SQL type
 --> shop/src/lib.rs:1:12
  |
1 | pub struct OrderCode(String);
  |            ^^^^^^^^^ the Rust type
  = shortest text: SQL needs at least 5, Rust needs at least 6
  = longest text: SQL allows 5, Rust allows 6
  = example: only SQL accepts "A0000"
  = example: only Rust accepts "A00000"
```

[Why dbtype-lint](docs/why.md) shows with a small example what the linter is for.
[examples](examples) has small demos to try, and the results for whole public projects.

## Use

On Linux and macOS, this puts the program into the current folder. Move it to a folder of your `PATH`:

```sh
curl -fsSL "https://github.com/ownrun/dbtype-lint/releases/latest/download/dbtype-lint-$(uname -s)-$(uname -m).tar.gz" |
  tar -xz dbtype-lint
```

With Rust, you can build it on any system:

```sh
cargo install --locked --git https://github.com/ownrun/dbtype-lint
```

Then compare the SQL with the code:

```sh
dbtype-lint --sql db/types.sql --rust shop
```

`--sql` takes files or folders with the types and tables as they are now. The output of
`pg_dump --schema-only` works too. `--rust` takes crates, folders or files.

If you only have migrations, give their folder:

```sh
dbtype-lint --migrations migrations --rust shop
```

For another database, add `--database mysql`, `sqlite`, `mariadb` or `cockroach`. More is in
[Databases](#databases).

For another language, write `--go`, `--typescript`, `--java`, `--kotlin` or `--python` instead of `--rust`, such as
`--go store`. More is in [Other languages](#other-languages).

Before a release, add `--since origin/main` to see [what has to come first](#the-order-of-a-change), the
migration or the new code.

The exit code is 1 if there is a finding. Add `--verbose` to see the pairs that match.

### GitHub Actions

After `actions/checkout`, on a runner with Linux or macOS, for x86-64 or ARM64. Others need Rust:

```yaml
- uses: ownrun/dbtype-lint@v0.8.10
  with:
    sql: db/types.sql
    rust: shop
```

For a folder with migrations, write `migrations: migrations` instead of `sql`. Each one takes several
paths, with spaces between them. For another database, add `database: mysql`.
For another language, write `go: store`, `typescript: src`, `java: src`, `kotlin: src` or `python: src` instead of
`rust`.

The action downloads the binary of its release, also if you pin the commit of that release. For other source, such
as that of `main`, it builds the linter, which needs Rust.

GitHub shows up to ten findings at their lines in the pull request, and the log has all of them. If you run the
linter in a step of your own, `--github` does the same.

### Start with an old project

An old project can have many columns without a type, or with one that cannot be compared. Put them in
a file, and only new ones fail:

```sh
dbtype-lint --sql db/types.sql --rust shop |
  sed -nE 's/^(unnamed:|not checked: cannot compare) ([^ :]*).*/\2/p' > db/known.txt
dbtype-lint --sql db/types.sql --rust shop --known db/known.txt
```

The action has the same option: `known: db/known.txt`. When a column gets its type, the linter asks
you to delete its line. Lines that start with `#` are comments.

A line also silences what [Every column](#every-column) finds about its column. Two rules that differ
cannot be listed.

A line can also [name the type](#name-the-type-of-a-column) of a column, which is better than only
accepting it.

## Types match by name

`order_code` in SQL and `OrderCode` in Rust are a pair. The schema, underscores and capitals do
not count. If the names differ, [name the type](#name-the-type-of-a-column).

| Finding | Meaning |
| --- | --- |
| `differ` | The two sides accept different values, a `DEFAULT` breaks its own rule, or one of the [other checks](#every-column) fails |
| `missing` | An SQL type has a rule, but no Rust type has its name |
| `unnamed` | A column has a rule of its own that no Rust type repeats, or it is a text without a type |
| `outdated` | The file for `--known` has a line that is not needed anymore |
| `not checked` | The linter cannot read a rule, or cannot tell which field holds a column. It never guesses |

Two more kinds of lines are not errors:

- **`partly`:** the linter cannot read a step of the Rust check, for example one that parses a URL.
  Such a step only refuses more, so it is still certain that SQL accepts all that Rust accepts. SQL
  may accept more. If even that is not certain, the pair is `not checked`.
- **`left out`:** rules over several columns, rules about other values such as dates, lists such as
  `text[]`, and types that are not in the files, such as those of extensions.

For a column that takes any text, use a type without a rule: `CREATE DOMAIN shop.note AS text`.
It needs no Rust type. Columns with a foreign key are left out, because they repeat a value that
is checked elsewhere.

## Columns match by field

A column with a `CHECK` of its own is compared with the type of the struct field that holds it:
`users.username` with `User.username`, and so with `Username`.

```
differ: users.status and Status accept different values
 --> db/schema.sql:4:3
  |
4 |   status text NOT NULL CHECK (status IN ('active', 'banned'))
  |   ^^^^^^ the SQL column
  --> shop/src/user.rs:12:10
   |
12 | pub enum Status {
   |          ^^^^^^ the Rust type
 --> shop/src/user.rs:6:9
  |
6 |     pub status: Status,
  |         ^^^^^^ User.status holds Status
  = value: only Rust has `deleted`
  = example: only Rust accepts "deleted"
```

- **The struct** has the name of the table or its singular, such as `User` for `users`, or
  `diesel(table_name = users)`. If Diesel names the table, other structs do not count.
- **The field** has the name of the column, or gives it with `sqlx(rename)` or
  `diesel(column_name)`. `Option` does not count.
- **Structs in the struct** count too, with `sqlx(flatten)` or `diesel(embed)`: a column without a field in `User`
  can be in the struct that it embeds. Go and TypeScript work in the same way, with embedded structs and `extends`.
  The table must have all columns of the inner struct, as a query with a `JOIN` often fills others. That does not
  matter for the base of a TypeORM entity. In Go it does not matter if GORM or Bun writes the fields, only one struct
  is for the table, and at least half of the columns are there.

The column is `not checked`, with the reason, if it is unclear what to compare:

- Several structs fit and their types are not the same, or one struct fits several tables.
- The type of the field is not in the files, or several types have its name.
- Diesel stores another type (`serialize_as`, `deserialize_as`), or an enum writes its texts with
  code of its own, such as `ToSql`.

If there is no such field, or its type has no rule, such as `String`, the names of the table and the column
can still lead to a type: `orders.status` to `OrderStatus`, and `secret_proposals.kind` also to `ProposalKind`.
It must be the only type with that name. If both accept the same values, that is a `match`. If not, the names
can be a coincidence, so it is only a [`maybe`](#findings-that-you-do-not-want) with the rule `guessed-type`.

Any other column stays `unnamed`, and the finding says why, for example that only the type of the field has a rule.
`--known` accepts both `unnamed` and `not checked` columns, but not those that differ.

### Name the type of a column

Often the struct holds a plain `String`, and other code turns it into an enum. The linter cannot see
that, so write the type into the file for `--known`:

```
emails.body
emails.reason = EmailReason
```

`emails.body` may go without a type, and `emails.reason` is compared with `EmailReason`:

```
differ: emails.reason and EmailReason accept different values
 --> schema.sql:3:3
  |
3 |   reason text NOT NULL CHECK (reason IN ('welcome', 'receipt')),
  |   ^^^^^^ the SQL column
 --> src/lib.rs:9:10
  |
9 | pub enum EmailReason {
  |          ^^^^^^^^^^^ the Rust type
 --> known.txt:4:1
  |
4 | emails.reason = EmailReason
  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^ this line names the type
  = value: only Rust has `reminder`
  = example: only Rust accepts "reminder"
```

- The line counts more than the fields, so it also helps if several structs fit and do not agree.
- The name is the one in Rust, without a path. If no type or several types have it, the column is
  `not checked`.
- Such a column has to be compared. The file does not accept it if it differs or is `not checked`.
- An SQL type whose Rust type has another name gets a line too: `sort_type_enum = SortType`.

### Lengths

A Rust check with `len()` counts bytes, and SQL counts characters. For ASCII texts that is the same,
so a column is compared for those, and the finding says so.

A length such as `varchar(20)` alone, without a `CHECK`, only counts if the code allows longer texts:
`users.code holds 20 characters, and User.code allows 30`. That can be a rule in the code, `String(30)` of
SQLAlchemy, or `max_length=30` of SQLModel or Django. The database refuses those texts, or cuts them.
This is always a `maybe`, which `--maybe` prints, since other code can change the text on its way to the column:
a converter, a hook, a trigger, or the hash of a password. The finding also says what else is not clear, such as
a check that the linter cannot read. The file for `--known` does not hide it, but the rule `text-length`
[does](#findings-that-you-do-not-want).

## Every column

These checks need no rule in the database and no type with a name. They are about fields that match a column:

| Finding | Example | Rule |
| --- | --- | --- |
| `users.note can be NULL, and User.note cannot` | `note text` and `pub note: String` | |
| `orders.amount holds numbers that do not fit into Order.amount` | `bigint` and `i32` | |
| `orders.code holds 20 characters, and Order.code allows 30` | `varchar(20)` and `@Size(max = 30)`, `String(30)` or `max_length=30`, or an enum with a longer value | `text-length` |
| `orders.size and Order.size hold other kinds of values` | `bigint` and `String` | |
| `the table orders has no column for Order.gone` | a migration dropped or renamed the column | |
| ``orders.status can never hold `cancelled` `` | `WHERE status = 'cancelled'` in a query, but the rule has `canceled` | `impossible-value` |
| `ON DELETE SET NULL can never empty orders.owner_id` | the column is `NOT NULL` | |
| ``the table orders has no column `totl`, which this SQL names`` | `SELECT id FROM orders WHERE totl > 5` | `unknown-column` |
| `an INSERT leaves out orders.total, which needs a value` | the column is `NOT NULL` and has no default | `missing-value` |
| `an INSERT into orders names 3 columns and has 2 values` | `INSERT INTO orders (id, code, total) VALUES ($1, $2)` | `value-count` |
| `` `ON CONFLICT (code)` needs a unique index of orders on these columns`` | no key or unique index has exactly these columns | `conflict-key` |
| `this SQL names the table queue, which is now tasks` | a migration renamed or dropped the table | `dropped-table` |
| `this SQL writes NULL to orders.code, which refuses it` | the column is `NOT NULL` | `refused-value` |
| `this SQL writes orders.id, which only the database can fill` | the column is `GENERATED ALWAYS` | `refused-value` |
| `this SQL compares orders.note with NULL, which is never true` | `WHERE note = NULL` in place of `IS NULL` | `null-comparison` |
| ``this SQL names `users.name`, but reads nothing called users`` | `SELECT id FROM orders WHERE users.name = $1` | `unread-table` |
| ``no database can read this SQL: `ON` comes right after `JOIN` `` | `FROM orders o JOIN ON users u` | `broken-sql` |

- **NULL** is only checked where reading it fails or breaks the type: structs with `FromRow`, `Queryable`
  or `DeriveEntityModel`, Go fields with a `db` tag, TypeScript types, and
  primitive fields of JPA entities, such as `int` in Java and `Int` in Kotlin, and columns of
  SQLAlchemy with `nullable=False` or a type such as `Mapped[str]`, fields of SQLModel without `None`, and
  fields of Django without `null=True`.
  A column with a default does not count, and neither does one that the code reads with `COALESCE` or `IFNULL`, or that the database
  computes.
- **A missing column** is only reported if the code names the table, as Diesel, SeaORM, GORM, Bun, Drizzle,
  Prisma, TypeORM, JPA, Exposed, SQLAlchemy, SQLModel and Django do, and if every migration of the table could be followed.
  With GORM, Bun and TypeORM, fields of embedded structs and base classes count too.
- **Values in SQL** are looked for in the texts of the code, in partial indexes, and in rules over several
  columns. `"SELECT id " + "FROM orders"` is read as one text, and `?`, `{}`, `%s` and `${id}` as a value
  where nothing else can stand, as in `WHERE id = ${id}`. A query with other parts, such as `FROM ${table}`,
  or whose columns are not clear, is skipped. So are tests, and code in a folder of migrations.
- **How much was read** is in the last line, such as `SQL in the code: 120 checked, 9 skipped, 9 put together
  from parts`. `--verbose` says where the skipped ones are.
- **SQL that always fails:** a query that names a column its table does not have, an `INSERT` without a
  column that needs a value or with the wrong number of values, `ON CONFLICT` without its unique index, a
  table that a migration dropped, a value that its column refuses, a column of a table that the query does
  not read, and two words that can never follow each other.
  The linter is silent if a trigger can fill the column, if the code creates or changes the table itself, or
  if the query has several unknown names, as it is then for another database. It is also silent about
  `ON CONFLICT` if a block such as `DO $$ ... $$` changes a key of the table, and about a
  dropped table if the SQL files next to the migrations make it for a second database. A table that the
  query does not read is only reported if the code clearly runs the text as it is, for example in
  `db.Query("...")` or `@SqlQuery("...")`, since other texts can be parts of a larger query.
- **SQLite** keeps any value in any column, so sizes and kinds are not checked there.

### Findings that you do not want

The checks of SQL in the code, of lengths and of guessed types have a rule, which is also printed with each
finding. Put it into a comment on the line of the finding, above it, or above the start of the SQL. For a length,
that is the line with the name of the column or of the field, and for a guessed type, the one of the column or
of the type:

```go
// dbtype-lint: ignore unknown-column the old database still has it
db.Query("SELECT total FROM old.orders")
```

A comment that hides nothing is `outdated`, so none is left behind, except for `text-length` and `guessed-type`,
which can depend on the other code that the linter reads. `--ignore unknown-column` turns a rule
off, and `--ignore unknown-column=src/old` turns it off in one folder or file.

What looks wrong when the linter cannot be sure is a `maybe`: SQL that can be a part of a larger query, or
that names several unknown columns and so can be for another database, a [length](#lengths) that is too short, or
a type that [only its name](#columns-match-by-field) leads to.
The last line only counts them, `--maybe` prints them, and they never make the run fail.

## The order of a change

A migration and the code that needs it do not arrive at the same moment. `--since` compares with an earlier
version in git and says what fails in between:

```sh
dbtype-lint --migrations migrations --rust shop --since origin/main
```

```
order: run the migration before the new code: in origin/main, orders.status refuses "sent", which Status allows
order: stop the code of origin/main before the migration: after it, orders.status refuses "paid", which Status allows
```

These lines are not errors. If a change needs both, as a renamed column does, no order is safe, and that is a
finding. In GitHub Actions, add `since: origin/main`, and `fetch-depth: 0` to `actions/checkout`.

This includes a new `NOT NULL` column without a default: an `INSERT` in the old code leaves it out.

## Migrations

`--migrations` follows the SQL files of a folder and compares what they leave. It needs no database.

- **Order:** the numbers in the names decide, so `V2__a.sql` comes before `V10__b.sql`. The names of
  sqlx, Diesel and refinery work. `down.sql` and `.down.sql` files are skipped, and `1_users_down.sql` is if there
  is a `1_users_up.sql`.
- **Changes:** types, values of enums, tables, columns, rules and defaults can be added, renamed,
  changed and dropped. Rules without a name get the one that the database gives them.
- **Placeholders:** a schema such as `${schema}.orders` or `{{ .Schema }}.orders` is left away.
- **Order:** files go by their numbers. Folders of Prisma and Diesel go by their names, as in these tools.
- **Scripts:** a `DO` block without a condition is followed, and so is one that only creates what is
  missing.
- **Unclear changes:** if a script runs only in some cases, or a statement cannot be read, only what it
  names is `not checked`. A `left out` line says where it is.

A function that changes tables is not followed when a migration calls it. Columns from
`CREATE TABLE ... AS` are not known. Both get a `left out` line.

## Databases

The linter reads a rule the way the chosen database does. PostgreSQL is the default:

| | MySQL | SQLite |
| --- | --- | --- |
| Lists | `enum('a', 'b')` and `CHECK` | `CHECK` |
| `varchar(3)` | at most 3 characters | any length, because SQLite does not check it |
| `integer` | 32 bits, `tinyint` to `bigint`, also `unsigned` | always 64 bits |
| A Rust `bool` | fits a rule such as `IN (0, 1)` | the same |
| Patterns | `LIKE`, `REGEXP` | `LIKE`, which ignores capitals, and `GLOB` |
| Capitals | ignored, unless the collation ends with `_bin` or `_cs` | ignored with `COLLATE NOCASE` |
| Migrations | also `MODIFY`, `CHANGE`, `RENAME TABLE` and prepared statements | also tables that are built again under another name |

If the database ignores capitals, and only the capitals of two lists differ, the column is `not checked`.
So is a rule such as `name <> 'admin'`, because it refuses `Admin` too. `length(name) <= 20`
is `not checked` in MySQL, where it counts bytes.

In MySQL, `REGEXP '^[a-z]+$'` also accepts a line end after the text, which `^[a-z]+$` in other languages
does not. If that is the only difference, the pair is `partly`. With `\\z` for `$` it is a `match`.

**MariaDB** is read like MySQL, with its own patterns, where `$` accepts only `\n` after the text, and its
own names for rules, such as `CONSTRAINT_1`. `ADD COLUMN IF NOT EXISTS` works too.

**CockroachDB** is read like PostgreSQL. There, `integer` has 64 bits, `trim` takes away every kind of space,
and `.` in a pattern does not match a line end. `STRING`, `FAMILY`, `INDEX` in a table and the output of
`SHOW CREATE ALL TABLES` work too.

**YugabyteDB** uses the parser of PostgreSQL, so it has the same rules. `--database yugabyte` is another name
for `postgres`. It was not tested with a YugabyteDB server.

A `CHECK` needs MySQL 8.0.16 or newer. Older ones read it and forget it, and the linter cannot know that.

## Other languages

Types and columns are paired [by name](#types-match-by-name) and [by field](#columns-match-by-field), as
in Rust. The linter reads lists of values, and the functions that check one.

**Go**

- **Values:** the constants of a type, such as `const Paid Status = "paid"`, also with `iota`.
- **Checks:** a function such as `func NewSlug(s string) (Slug, error)`, or a method `Validate`, `Valid`
  or `IsValid`. The linter reads `if`, `switch`, loops over the characters, `regexp`, `len`,
  `utf8.RuneCountInString`, and the common functions of `strings`, `slices` and `unicode`.
- **Columns:** the fields of a struct such as `Order`, or of one with a `TableName` method. The tags
  `db`, `gorm`, `bun`, `boil` and `pg` name a column. Pointers, `sql.Null[Status]` and the
  `NullStatus` of sqlc work too. So do embedded structs, also from other packages of the same `go.mod`, and
  `gorm:"embedded;embeddedPrefix:author_"` and `bun:"embed:author_"`.
- **Tags of `validator`:** `validate:"oneof=new paid"` or `binding:"max=20"`, if another tag of the same
  field names the column. Only `required` is no rule.
- **Free texts:** Go can turn any text into a `Status`. If the column has no list of values either, only
  the constants that the database refuses are reported.
- **Not checked:** types with a `Value` method that writes other texts, and numbers with a constant such
  as `StatusCount`, which can be a value or not.

**TypeScript**

- **Values:** unions such as `'new' | 'paid'`, enums, lists and objects with `as const`, `z.enum`, the
  enums of Drizzle, `Exclude`, `Extract`, and texts such as `` `${Scope}:read` ``.
- **Checks:** zod schemas such as `z.string().min(3).regex(/^[a-z]+$/)`, functions such as
  `parseSlug(value: string): Slug`, `value is Slug` and `asserts value is Slug`, and classes with one
  value and a check in the constructor or in a static method.
- **Columns:** the properties of an interface, type or class such as `Order`, `OrderRow` or
  `OrdersTable`, the tables of Drizzle, `@Entity('orders')` of TypeORM, and the `Database` interface of
  Kysely. `roleName` fits the column `role_name`. `extends Audit` adds the properties of `Audit`, but
  `extends Omit<Audit, 'id'>` adds nothing.
- **`z.object`:** its fields are columns if the type has the name of the table:
  `type Order = z.infer<typeof orderSchema>`. Without any type for the schema, `orderSchema` counts as the
  type `Order`, unless the code has another one for the table.
- **`class-validator`:** `@IsIn`, `@IsEnum`, `@Length`, `@MaxLength`, `@Min`, `@Max`, `@Matches` and the like,
  on a field of a class with `@Entity`. Another class can be the body of a request, and is not compared.
- **Prisma:** the enums and models of `*.prisma` files, with `@map` and `@@map`. Give the folder of the
  schema too: `--typescript src prisma`.
- **Not checked:** other calculated types, such as `Uppercase<Status>`, and a `z.object` with
  `.partial()`, `.omit()` or `.extend()`.

**Java and Kotlin**

Both are read with `--java` and with `--kotlin`. The option only decides the name in the messages.

- **JPA:** the fields of a class with `@Entity`. `@Enumerated(EnumType.STRING)` stores the names of an enum,
  and without it JPA stores the positions 0, 1, 2. The messages say `Status by name` or `Status by number`.
  `@Table` and `@Column` name the table and the column.
- **Exposed:** objects such as `object Orders : Table("orders")`, with `enumerationByName`, `enumeration`,
  `varchar`, `integer` and the others.
- **Other enums:** an enum pairs with the SQL type of its name, and a class such as `Order` with the table
  `orders`, if no class names its table. Code can write the names of an enum, also in small letters, a value of
  the constructor such as `PAID("paid")`, or `@JsonProperty`. The linter takes the way that shares a value with
  the SQL. If several do, or none, the enum is `not checked`. So are fields with a converter.
- **Jakarta Validation:** `@Size`, `@NotBlank`, `@NotEmpty`, `@Pattern`, `@Min`, `@Max`, `@Positive` and
  `@Negative` on a field of an entity. In a Kotlin constructor, only `@field:Size` checks the field.
- **SQL in code:** also `@Query` with `nativeQuery = true`. JPQL is skipped.
- **Classes with one value:** the checks in the constructor, such as `require(value.length <= 20)` in Kotlin or
  `if (value.isBlank()) throw ...` in a Java record. The linter reads lengths, numbers, patterns, `isBlank` and
  the like. A class is `not checked` if its constructor is private or changes the value in another way.
  A constructor can clean the value first, with `trim`, `strip`, `toLowerCase` or `toUpperCase`.
- **Other classes of an entity:** it has the fields of its `@MappedSuperclass` and of each `@Embeddable` class in
  it, with the names from `@AttributeOverride`. With annotations on the methods, the methods are read.
- **Not read:** Room, because Android keeps those tables in the app.

**Python**

- **Values:** the classes of `enum`, such as `class Status(str, Enum)`, also with `auto()` in a `StrEnum`, and
  `Literal["new", "paid"]` with a name or in the field.
- **SQLAlchemy:** the fields of a class with `__tablename__`, by `Mapped[...]`, `mapped_column` or `Column`, and
  `Table("orders", metadata, ...)`. Columns of mixins and of bases with `__abstract__` count too. A class without a
  `__tablename__` of its own adds its columns to the table of its base. `db.Model` of Flask-SQLAlchemy works too.
- **SQLModel:** the fields of a class with `table=True`, also those of its bases. Without `nullable=`, only
  `Optional` or `| None` allows NULL, and not a default. With `sa_column=Column(...)`, nothing else of the field
  counts, as in SQLModel itself. A field that a function of your own makes is not compared.
- **Django:** the fields of a model, also those of its abstract bases.
  - The table is the `db_table`, or the label of the app and the name of the class: `shop_order`. The label is in the
    `AppConfig` of the app, or it is the name of the folder with `models.py`.
  - The values are those of `choices`, such as `State.choices` or `[("new", "New")]`. Django has no rule for them in
    the database, so they only count if you wrote a `CHECK` or an enum. With `blank=True`, the empty text is one of
    them. The `choices` of a `PositiveIntegerField` do not count.
  - A field class of your own says too little, so only its `null=` counts.
  - If two models have the same table, they are for two databases. If only one has the columns of the table, the
    other one is not compared.
- **Names or values:** for `Enum(Status)`, `Mapped[Status]` and `status: Status` of SQLModel, SQLAlchemy stores the
  *names*, such as `NEW`, and not the values, such as `new`, unless `values_callable` says so. The messages say `Status by name` or
  `Status by value`. If a type of your own or a `type_annotation_map` writes the enum, the linter takes the way that
  shares a value with the SQL.
- **Schemas:** with `{"schema": "auth"}` in `__table_args__`, or `schema="auth"`, a model of `auth.users` is not
  compared with `public.users`.
- **SQL in code:** also `text("...")`, `%s`, `%(id)s` and `:id`. SQL with the placeholders of
  another database is skipped, such as `?` for PostgreSQL and `%s` for SQLite.
- **Lengths:** `String(30)` or `CharField(max_length=30)` for a `varchar(20)` is a [`maybe`](#lengths). `Text(500)`
  says nothing.
- **Not read:** Alembic and Django migrations. Give the linter the output of `pg_dump --schema-only`, or the files of
  `manage.py sqlmigrate`. Also not read are the checks of Pydantic, and the queries of the Django ORM.

`len(s)` in Go counts bytes, and lengths in TypeScript, Java and Kotlin count an emoji twice. SQL counts
characters. Such a check is `partly` read, unless the texts can only be ASCII.

Test files, `vendor`, `node_modules` and `target` are skipped.

## What it reads

- **SQL:** `CREATE DOMAIN`, also on top of other domains, `CREATE TYPE ... AS ENUM`, `varchar(n)`,
  whole numbers, `bytea` and the columns of tables. Rules can use lengths, limits, lists of values, the
  first byte, `btrim`, `lower`, `LIKE`, patterns, `AND` and `OR`.
- **Rust enums:** the texts come from `sqlx` or
  [diesel-derive-enum](https://docs.rs/diesel-derive-enum), also inside of `cfg_attr`, or from SeaORM if
  `as_str` says nothing else. Without them, `as_str`, `strum` and `serde` have to agree. `serde` alone is `not checked`, because it shows what
  JSON gets and not what the database gets, unless `Display` writes the same texts. An enum with
  `#[repr(i16)]` and a number for each variant is read as numbers, if its `TryFrom` accepts the same
  ones.
- **Fields with `#[validate(...)]`:** `length`, `range`, `regex` and `contains` of the crate
  [validator](https://docs.rs/validator), in a struct that is a row, such as one with `FromRow`, `Queryable`
  or `DeriveEntityModel`.
- **Rust newtypes:** [nutype](https://docs.rs/nutype), and types around a text, a whole number, bytes
  or another newtype. The linter reads every public function that makes the type. The checks have to
  be steps such as `if ... { return Err(...) }` or `ensure!(...)` over the length, the characters,
  parts of the text, such as those of `split_once`, or a `Regex`.

A newtype with a public field, or with `Deserialize` and no `serde(try_from)`, can be filled without
its check. The linter says so.

## Which projects it suits

It suits projects that give their SQL types names, and use the same names in Rust, and projects with
a `CHECK` on the column and a Rust type in the field. In other projects:

- **Plain `text` columns:** each one is reported as `unnamed`, so expect a long list at first. `--known`
  accepts the old ones.
- **Migrations in code,** such as those of SeaORM or Alembic: the linter reads only SQL files. Give it the
  output of `pg_dump --schema-only`.
- **Different names:** `listing_type_enum` and `ListingType` are not seen as a pair until a line
  [names the type](#name-the-type-of-a-column).

The linter compares types and values. It does not check the types in a query, as `sqlx` does.

## How it compares

Both rules become the same small form: the length, the first, middle and last characters, patterns
and lists of words. The linter then reads both side by side, one character at a time, through every state they
can reach. The answer is complete, not a sample, and a difference comes with the shortest text that
shows it. Numbers are compared as ranges.

## License

[Apache-2.0](LICENSE)
