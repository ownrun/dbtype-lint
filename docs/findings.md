# Findings

## What the first word means

These make the run fail:

| Word | Meaning |
| --- | --- |
| `differ` | The database and the code do not agree |
| `unnamed` | A column has a rule or takes any text, and its field in the code is only a text, such as `String`. Give it a type of its own, or put it into [the file of known columns](setup.md#start-with-an-old-project) |
| `not checked` | The linter cannot read a rule, or cannot tell what belongs together. It says why |
| `missing` | An SQL type has a rule, and no type in the code has its name |
| `outdated` | A line or a comment that hides a finding is not needed any more |

These are only for information:

| Word | Meaning |
| --- | --- |
| `order` | What has to come first, the [migration or the new code](databases.md#the-order-of-a-change). It fails only if no order is safe |
| `partly` | The database accepts all that the code accepts, and maybe more. The code has a check that the linter cannot read |
| `left out` | Not compared: rules over several columns, dates, lists such as `text[]`, and types of extensions |
| `maybe` | It looks wrong, but the linter cannot be sure. Only `--maybe` prints it |
| `match` | Both accept the same. Only `--verbose` prints it |

## What is compared with what

```mermaid
flowchart LR
    subgraph Database
        type["type<br>order_status"]
        column["column<br>orders.status"]
    end
    subgraph Code
        enum["enum<br>OrderStatus"]
        field["field<br>Order.status"]
    end
    type -- "same name" --> enum
    column -- "same table and column" --> field
    field -- "its type" --> enum
```

**Types** match by name. `order_code` and `OrderCode` are the same, as the schema, underscores and capitals do not
count.

**Columns** match by field. For the column `users.status`:

- The struct or class is `User`, or one that names the table, as in `diesel(table_name = users)`.
- The field is `status`, or one that names the column, as in `sqlx(rename = "status")`.
- Fields of embedded structs and of base classes count too.

If there is no such field, or it is only a `String`, the linter tries the names: `orders.status` fits `OrderStatus`. If
both have the same values, that is a `match`. If not, the column stays `unnamed`, and `--maybe` shows the difference.

A column is `not checked` in these cases:

- Several structs fit and do not agree.
- Its type is not in the files.
- The code writes the values in a way of its own.

Then you can [name the type](setup.md#name-the-type-of-a-column).

A column with a foreign key is left out, as its rule is in the other table.

For a column that takes any text on purpose, you can use a type without a rule: `CREATE DOMAIN shop.note AS text`.
The linter then does not check NULL for it either.

## Values

```
differ: shop.order_code and OrderCode accept different values
  = example: only SQL accepts "A0000"
  = example: only Rust accepts "A00000"
```

Each example is one of the shortest texts that only one side accepts. Here SQL wants four digits, and Rust five.

The linter compares lists of values, lengths, patterns, numbers and bytes.

It also reports a `DEFAULT` that breaks the rule of its own column.

## Fields and columns

These need no rule in the database:

| Finding | Example |
| --- | --- |
| `users.note can be NULL, and User.note cannot` | `note text` and `pub note: String` |
| `the table orders has no column for Order.gone` | A migration dropped or renamed the column |
| `orders.amount holds numbers that do not fit into Order.amount` | `bigint` and `i32` |
| `orders.size and Order.size hold other kinds of values` | `bigint` and `String` |
| `orders.code holds 20 characters, and Order.code allows 30` | `varchar(20)` and `String(30)`. Always a `maybe` |
| `ON DELETE SET NULL can never empty orders.owner_id` | The column is `NOT NULL` |

- **NULL** is only reported where it breaks the code that reads the row:
  - Rust structs with `FromRow`, `Queryable` or `DeriveEntityModel`
  - Go fields with a `db` tag
  - tables of Drizzle, Prisma, TypeORM and Kysely
  - fields such as `int` in JPA
  - models of SQLAlchemy, SQLModel and Django
- NULL is not reported if the column has a default, or if the code reads it with `COALESCE`.
- **A missing column** is only reported if the code names its table, as Diesel, SeaORM, GORM, Bun, Drizzle, Prisma,
  TypeORM, JPA, Exposed, SQLAlchemy, SQLModel and Django do. A struct of sqlx does not. The linter must also be able to
  follow all migrations of that table.
- **Lengths** are a `maybe`, as other code can change the text on its way to the column.

## SQL in the code

The linter also reads the queries in your code:

| Rule | Example |
| --- | --- |
| `impossible-value` | `WHERE status = 'cancelled'`, but the rule has `canceled` |
| `unknown-column` | `SELECT id FROM orders WHERE totl > 5` |
| `missing-value` | An `INSERT` leaves out a column that is `NOT NULL` and has no default |
| `value-count` | `INSERT INTO orders (id, code, total) VALUES ($1, $2)` |
| `refused-value` | An `INSERT` writes NULL to a `NOT NULL` column, or a value to a `GENERATED ALWAYS` one |
| `conflict-key` | `ON CONFLICT (code)` without a unique index on exactly these columns |
| `dropped-table` | A migration renamed or dropped the table |
| `null-comparison` | `WHERE note = NULL` in place of `IS NULL` |
| `unread-table` | `SELECT id FROM orders WHERE users.name = $1` |
| `broken-sql` | `FROM orders o JOIN ON users u` |

- It reads whole texts, also with placeholders such as `?`, `$1`, `%s` or `${id}`. A query with an unknown table, such
  as `FROM ${table}`, is skipped.
- Tests and the code in a folder of migrations are skipped.
- It stays silent if something else can explain it: a trigger that fills the column, code that makes the table itself,
  or a query for another database.
- The last line says how much was read. `--verbose` says what was skipped, and where.

## Turn off a finding

Some findings end with a line such as `= rule: unknown-column`. You can turn them off by that name. Write it into a
comment on the line of the finding, on the line above, or above the start of the SQL:

```go
// dbtype-lint: ignore unknown-column the old database still has it
db.Query("SELECT id, total FROM old.orders")
```

| To turn off a rule | Write |
| --- | --- |
| in one place | the comment above |
| in one folder or file | `--ignore unknown-column=src/old` |
| everywhere | `--ignore unknown-column` |

The names are those in [SQL in the code](#sql-in-the-code), and two for a `maybe`: `text-length` for lengths, and
`guessed-type` for a type that only its name connects with the column. For other findings, use
[the file of known columns](setup.md#start-with-an-old-project).

A comment that hides nothing is `outdated`, except for `text-length` and `guessed-type`.
