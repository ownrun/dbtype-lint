# Examples

Each folder has a `run.sh`. It runs the installed linter and builds nothing:

```sh
cargo install --locked --git https://github.com/ownrun/dbtype-lint
examples/demo-columns/run.sh
```

Each example has something to find, so the exit code is 1.

## Demos

Each `demo` folder is a small project with one or two differences to find. `output.txt` is what the
linter prints, and a test keeps it up to date.

| Folder | Shows |
| --- | --- |
| [demo-types](demo-types) | SQL types and Rust types with the same name: a pattern, a length and an enum |
| [demo-columns](demo-columns) | Columns with a `CHECK`, compared with the type of the struct field |
| [demo-numbers](demo-numbers) | Whole numbers and bytes |
| [demo-mysql](demo-mysql) | MySQL: an `enum` column, and a `CHECK` on an unsigned number |
| [demo-sqlite](demo-sqlite) | SQLite: `GLOB`, and a migration that builds a table again |
| [demo-go](demo-go) | Go: constants, `iota`, struct tags and a constructor with a check |
| [demo-typescript](demo-typescript) | TypeScript: a list with `as const`, a union in an interface and a zod schema |
| [demo-java](demo-java) | Java: `@Enumerated` with and without `EnumType.STRING`, `@Pattern`, and `int` for NULL |
| [demo-kotlin](demo-kotlin) | Kotlin: an enum with texts, a table of Exposed, and a value in a query |
| [demo-links](demo-links) | A struct that holds plain texts, so `known.txt` names the types. |

## Public projects

The other folders are for public projects. Their `run.sh` first downloads the code at a fixed commit
to the folder `code`, only the parts that the linter reads, and never runs it. It needs Git 2.49.

`result.txt` has the result without the lines of code and without the `unnamed` columns, and CI checks that
it stays the same. A change
in the linter that breaks real code shows up here.

### Bugs that the projects fixed

The code is from the commit before the fix, so the linter still finds the bug. In each one, Rust had
a value that the database refused.

| Project | The linter finds | The fix |
| --- | --- | --- |
| [windmill](https://github.com/windmill-labs/windmill), a workflow engine | A migration built `asset_kind` again without `variable` | [`affecda`](https://github.com/windmill-labs/windmill/commit/affecdad04e95e1e1fd26bd6bcdd0ec6e3c7a28e) |
| [ai-memory](https://github.com/akitaonrails/ai-memory), a memory for coding agents | Sessions of `cursor`, `gemini-cli`, `claude-desktop` and `openclaw` were not stored | [`ef50d27`](https://github.com/akitaonrails/ai-memory/commit/ef50d27096618f9f8f2bfaed52384acab0b8f491) |
| [lemmy](https://github.com/LemmyNet/lemmy), a link aggregator | `Controversial` was missing from `sort_type_enum`, after all migrations since 2019 | [`9785b20`](https://github.com/LemmyNet/lemmy/commit/9785b2084357fe614ec615ef15123891245d93c3) |
| [modrinth](https://github.com/modrinth/code), a platform for Minecraft mods | `linked_server_project` was missing. `user_synced` is only in Rust on purpose | [`bf93b53`](https://github.com/modrinth/code/commit/bf93b531ce70cb1dae51b48aba278997ee289408) |
| [artifact-keeper](https://github.com/artifact-keeper/artifact-keeper), an artifact registry | `completed_with_errors` was missing, so partly successful jobs were stored as failed | [`cd4fb02`](https://github.com/artifact-keeper/artifact-keeper/commit/cd4fb02531ac4bc0d25557723523c4d959d7e31f) |

### Larger checks

| Project | Result |
| --- | --- |
| [nautilus_trader](https://github.com/nautechsystems/nautilus_trader), a trading engine | 9 of its 11 enum types match. One differs: SQL still has `NO_TRAILING_OFFSET`, which is no variant in Rust. One enum has texts that the linter cannot tell |
| [scryer](https://github.com/scryer-media/scryer), a media manager | 7 columns in three migrations match. One differs: `replacement_imported` is only in Rust. That is on purpose, because the code never stores it |

Both differences here are harmless. They show what the linter finds, and are no bug reports.

### Whole projects

The rest shows the linter on more languages and databases. None of these results is a bug report. `unnamed`
columns, which have no type of their own, are only counted in the last line of a result.

| Project | Language | Database | Match | Differ | Note |
| --- | --- | --- | --- | --- | --- |
| [coder](https://github.com/coder/coder), development environments | Go | PostgreSQL | 106 | 5 | Go still has the deprecated scope `all`, and only SQL has `window` |
| [hatchet](https://github.com/hatchet-dev/hatchet), a task queue | Go | PostgreSQL | 72 | 0 | Go has no type for 28 SQL types in the folders that are read |
| [paperclip](https://github.com/paperclipai/paperclip), agents for companies | TypeScript | PostgreSQL | 81 | 0 | 81 lists of values match, and nothing differs |
| [dependency-track](https://github.com/DependencyTrack/dependency-track), a check of software components | Java | PostgreSQL | 8 | 1 | Only SQL has `UNASSIGNED`, which the severity of a policy cannot be |
| [hiero-mirror-node](https://github.com/hiero-ledger/hiero-mirror-node), an archive of a public ledger | Java | PostgreSQL | 8 | 0 | `known.txt` names four types, such as `token_type = TokenTypeEnum` |
| [kestra](https://github.com/kestra-io/kestra), a workflow engine | Java | PostgreSQL, MySQL | 2 | 0 | The states match in both. `log_level` is an enum of SLF4J |
| [memos](https://github.com/usememos/memos), notes | Go | SQLite, MySQL | 6 | 0 |  |
| [midday](https://github.com/midday-ai/midday), tools for freelancers | TypeScript | PostgreSQL | 4 | 0 |  |
| [vibe-kanban](https://github.com/BloopAI/vibe-kanban), a board for coding agents | Rust | SQLite, PostgreSQL | 3 | 0 | The types for PostgreSQL are in the crate `api-types`, which is not read |
| [bpdm](https://github.com/eclipse-tractusx/bpdm), business partner data | Kotlin | PostgreSQL | 2 | 0 |  |

These have no rule to compare with a type. They show that the linter can follow their tables and reports
nothing wrong: [cap](https://github.com/CapSoftware/Cap), [codex](https://github.com/openai/codex),
[homarr](https://github.com/homarr-labs/homarr), [komga](https://github.com/gotson/komga),
[openfga](https://github.com/openfga/openfga), [openstatus](https://github.com/openstatusHQ/openstatus),
[pocket-id](https://github.com/pocket-id/pocket-id), [screenpipe](https://github.com/screenpipe/screenpipe),
[tabby](https://github.com/TabbyML/tabby), [trino-gateway](https://github.com/trinodb/trino-gateway).

### Add a project

It has to be public, and its tables or its migrations have to be SQL files. Do not add a bug that the
project does not know of yet: tell the project first. Add a folder with:

- `run.sh`: download the code at a fixed commit, and run the linter.
- `known.txt`, if it needs one: the file for `--known`.
- `result.txt`: the lines of the output that CI compares.
