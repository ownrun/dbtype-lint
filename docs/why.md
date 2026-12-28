# Why dbtype-lint

The same list is often written twice: as an enum in Rust, and as a `CHECK` in the database. If you
add a value to one and forget the other, the code still compiles. It fails when a user sends that
value.

This happened in [ai-memory](https://github.com/akitaonrails/ai-memory), which stores the sessions of
coding agents:

```mermaid
sequenceDiagram
    participant Agent as Cursor
    participant Rust
    participant Database
    Agent->>Rust: agent = "cursor"
    Note over Rust: in the enum
    Rust->>Database: INSERT 'cursor'
    Note over Database: not in the CHECK
    Database--xRust: CHECK constraint failed
```

They fixed it for one agent, `omp`. Four others had the same problem:

| Agent | In Rust | In the database |
| --- | --- | --- |
| `claude-code`, `codex`, `open-code`, `other` | yes | yes |
| `omp` | yes | yes, after the first fix |
| `cursor`, `gemini-cli`, `claude-desktop`, `openclaw` | yes | **no** |

dbtype-lint reads the SQL and the Rust code, and finds all four:

```
differ: sessions_new.agent_kind and AgentKind accept different values
  = value: only Rust has `claude-desktop`, `cursor`, `gemini-cli`, `openclaw`
  = example: only Rust accepts "cursor"
```

The project added them in [a second fix](https://github.com/akitaonrails/ai-memory/commit/ef50d27096618f9f8f2bfaed52384acab0b8f491).
Four more projects [fixed bugs like this](../examples/README.md#bugs-that-the-projects-fixed).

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
