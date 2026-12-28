# Why dbtype-lint

The same list is often written twice: as an enum in Rust, and as a `CHECK` in the database. If you
add a value to one and forget the other, the code still compiles. It fails when the server stores
that value.

For example, someone adds `Deleted` to the enum, but not to the table:

```rust
pub enum Status {
    Active,
    Banned,
    Deleted,
}
```

```sql
status text NOT NULL CHECK (status IN ('active', 'banned'))
```

```mermaid
sequenceDiagram
    participant User
    participant Rust
    participant Database
    User->>Rust: delete my account
    Note over Rust: Deleted is in the enum
    Rust->>Database: UPDATE status = 'deleted'
    Note over Database: not in the CHECK
    Database--xRust: CHECK constraint failed
```

dbtype-lint reads the SQL and the Rust code, and finds it before a user does:

```
differ: users.status and Status accept different values
  = value: only Rust has `deleted`
  = example: only Rust accepts "deleted"
```

To try it, run [this example](../examples/demo-columns).

## Use it

```sh
cargo install --locked --git https://github.com/ownrun/dbtype-lint
pg_dump --schema-only mydb > schema.sql
dbtype-lint --sql schema.sql --rust src
```

It does not run your code or connect to the database. It also compares lengths, patterns and numbers.

Then add it to [GitHub Actions](../README.md#github-actions), so a change of only one side fails the
build. If an old project has many findings, [start with a list](../README.md#start-with-an-old-project)
of the columns to skip.

## When it does not help

- The database has no rule, only a plain `text` column.
- You only have migrations. It does not replay them, so use `pg_dump`.
- The mistake is in a query. It only compares types.
