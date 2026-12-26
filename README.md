# dbtype-lint

**Check that your PostgreSQL types and your Rust types accept the same values.**

A server often checks a value in Rust, and the database checks it again. When the two rules
differ, the database refuses values that Rust accepted, or allows values that Rust never would.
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
```

## Use

```sh
cargo install --locked --git https://github.com/ownrun/dbtype-lint
dbtype-lint --sql db/types.sql --rust shop
```

`--sql` takes files or folders with the types and tables as they are now, not migrations. The
output of `pg_dump --schema-only` works too. `--rust` takes crates, folders or files.

The exit code is 1 if there is a finding, so it can run in CI.

## Types match by name

`order_code` in SQL and `OrderCode` in Rust are a pair. The schema, underscores and capitals do
not count.

| Finding | Meaning |
| --- | --- |
| `differ` | The two types accept different values |
| `missing` | An SQL type has a rule, but no Rust type has its name |
| `unnamed` | A column has a rule of its own instead of a type, or it is a text without a type |
| `not checked` | The linter cannot read a rule. It never guesses |

For a column that takes any text, use a type without a rule: `CREATE DOMAIN shop.note AS text`.
It needs no Rust type. Columns with a foreign key are left out, because they repeat a value that
is checked elsewhere.

## What it reads

- **SQL:** `CREATE DOMAIN`, also on top of other domains, `CREATE TYPE ... AS ENUM`, `varchar(n)`
  and the columns of tables. Rules for text can use lengths, lists of values, `btrim`, and patterns
  of one run of characters, such as `^[a-z][a-z0-9_]*$`. Rules for `smallint`, `integer` and
  `bigint` can use comparisons, `BETWEEN`, `IN`, `AND` and `OR`, and so can `octet_length` of a
  `bytea`.
- **Rust:** enums with names from `strum`, `serde` or `sqlx`, [nutype](https://docs.rs/nutype)
  newtypes, and newtypes that check their text in `FromStr`, `TryFrom` or a constructor. The checks
  have to be plain `if ... { return Err(...) }` steps over the length and the characters.
  Newtypes around a whole number, such as `NonZeroU32`, or around bytes, such as `[u8; 32]`, count
  with the limits of that type and those of nutype.

No type can hold a rule over several columns or about the length of a list. The linter does not
compare such rules, or rules about other values such as dates and JSON. It prints each of them as
`left out`, so that nobody takes them for checked. They do not change the exit code.

## How it compares

Both rules become the same small form: the length, the first, middle and last characters, and lists
of words. The linter then reads both side by side, one character at a time, through every state they
can reach. The answer is complete, not a sample, and a difference comes with the shortest text that
shows it. Numbers are compared as ranges.

## License

[Apache-2.0](LICENSE)
