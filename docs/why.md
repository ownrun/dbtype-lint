# Why dbtype-lint

The same list is often written twice: as an enum in the code, and as a `CHECK` in the database. If you
add a value to one and forget the other, the code still compiles. It fails when the server stores
that value.

For example, someone adds `Deleted` to the enum, but not to the table:

```rust
#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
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

dbtype-lint reads the SQL and the Rust code, and finds it before a user does. In short:

```
differ: users.status and Status accept different values
  = value: only Rust has `deleted`
  = example: only Rust accepts "deleted"
```

To try it, run [this example](../examples/demo-columns). To use it in your project, go to [Start](../README.md#start).

## When it helps

It helps most if the database has rules, such as `CHECK`, `ENUM` or `varchar(20)`, or if the code names its tables, as
[these libraries](languages.md) do. It also finds [other problems](findings.md), such as NULL and dropped columns.

## When it does not help

- The database has no rules, only plain `text` columns. Then there are no values to compare. The linter still checks
  NULL, missing columns and the SQL in the code, and lists each text column without a type as `unnamed`.
- The code puts a query together from parts. The linter checks only queries that it can read as a whole.
- You want to check the types in a query. `sqlx` does that, and this linter does not.
