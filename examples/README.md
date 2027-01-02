# Examples

Each folder has a `run.sh`. It needs [the program](../README.md#start) in your `PATH`, and builds nothing:

```sh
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
| [demo-python](demo-python) | Python: SQLAlchemy stores the names of an enum, and `Mapped[str]` for NULL |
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
| [modrinth](https://github.com/modrinth/code), a platform for Minecraft mods | `linked_server_project` was missing. `user_synced` is only in Rust on purpose. In the server, an `ON CONFLICT` has no unique index, and a `DELETE` compares with `= NULL` | [`bf93b53`](https://github.com/modrinth/code/commit/bf93b531ce70cb1dae51b48aba278997ee289408) |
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
| [paperclip](https://github.com/paperclipai/paperclip), agents for companies | TypeScript | PostgreSQL | 102 | 0 | For 21 columns, only the names lead to the type, such as `issues.visibility` to `IssueVisibility` |
| [dependency-track](https://github.com/DependencyTrack/dependency-track), a check of software components | Java | PostgreSQL | 9 | 1 | Only SQL has `UNASSIGNED`, which the severity of a policy cannot be |
| [hiero-mirror-node](https://github.com/hiero-ledger/hiero-mirror-node), an archive of a public ledger | Java | PostgreSQL | 8 | 0 | `known.txt` names four types, such as `token_type = TokenTypeEnum` |
| [kestra](https://github.com/kestra-io/kestra), a workflow engine | Java | PostgreSQL, MySQL | 2 | 0 | The states match in both. `log_level` is an enum of SLF4J |
| [memos](https://github.com/usememos/memos), notes | Go | SQLite, MySQL | 6 | 0 |  |
| [midday](https://github.com/midday-ai/midday), tools for freelancers | TypeScript | PostgreSQL | 4 | 0 |  |
| [vibe-kanban](https://github.com/BloopAI/vibe-kanban), a board for coding agents | Rust | SQLite, PostgreSQL | 3 | 0 | The types for PostgreSQL are in the crate `api-types`, which is not read |
| [bpdm](https://github.com/eclipse-tractusx/bpdm), business partner data | Kotlin | PostgreSQL | 2 | 0 |  |

The next projects are compared at one commit, and the last column counts what differs:

- `missing columns`: the code has a column that its table does not have.
- `NULL`: the column can be NULL, and the field in code cannot. It matters only if a row has NULL.
- `values`: only one side has a value.
- `value in SQL`: a query, rule or index uses a value that the column cannot hold.
- `kind of value`: the column holds numbers and the field holds texts, or the other way round.
- `size of a number`: the column holds larger numbers than the field.
- `SET NULL`: the foreign key empties a column that is `NOT NULL`.

A difference is no proof of a bug: the other code of the project can prevent it. For example, `canceled` in
Fleet is only sent and never stored, and Formbricks lets nobody choose `members` for an exemption.

| Project | Language | Database | Match | Differ | What differs |
| --- | --- | --- | --- | --- | --- |
| [trigger.dev](https://github.com/triggerdotdev/trigger.dev), background jobs | TypeScript | PostgreSQL | 65 | 0 |  |
| [langfuse](https://github.com/langfuse/langfuse), traces of LLM apps | TypeScript | PostgreSQL | 63 | 0 |  |
| [formbricks](https://github.com/formbricks/formbricks), surveys | TypeScript | PostgreSQL | 60 | 1 | 1 values |
| [cal.com](https://github.com/calcom/cal.com), scheduling | TypeScript | PostgreSQL | 47 | 0 |  |
| [documenso](https://github.com/documenso/documenso), signing of documents | TypeScript | PostgreSQL | 31 | 0 |  |
| [alf.io](https://github.com/alfio-event/alf.io), ticket sales | Java | PostgreSQL | 7 | 4 | 3 values, 1 query that always fails |
| [hoppscotch](https://github.com/hoppscotch/hoppscotch), an API client | TypeScript | PostgreSQL | 7 | 0 |  |
| [fleet](https://github.com/fleetdm/fleet), device management | Go | MySQL | 5 | 37 | 35 NULL, 2 values |
| [ente](https://github.com/ente-io/ente), photos with encryption | Go | PostgreSQL | 5 | 8 | 3 values, 5 value in SQL |
| [lakekeeper](https://github.com/lakekeeper/lakekeeper), an Iceberg catalog | Rust | PostgreSQL | 5 | 0 |  |
| [concourse](https://github.com/concourse/concourse), a build server | Go | PostgreSQL | 4 | 0 |  |
| [lobe-chat](https://github.com/lobehub/lobe-chat), a chat app | TypeScript | PostgreSQL | 3 | 1 | 1 NULL |
| [mattermost](https://github.com/mattermost/mattermost), team chat | Go | PostgreSQL | 2 | 3 | 3 values |
| [docs.rs](https://github.com/rust-lang/docs.rs), documentation of Rust packages | Rust | PostgreSQL | 2 | 0 |  |
| [river](https://github.com/riverqueue/river), a job queue | Go | PostgreSQL | 2 | 0 |  |
| [procrastinate](https://github.com/procrastinate-org/procrastinate), a task queue | Python | PostgreSQL | 2 | 1 | 1 NULL |
| [listenbrainz](https://github.com/metabrainz/listenbrainz-server), a history of music | Python | PostgreSQL | 1 | 3 | 2 values, 1 NULL |
| [supabase-auth](https://github.com/supabase/auth), the login server of Supabase | Go | PostgreSQL | 1 | 30 | 29 NULL, 1 size of a number |
| [kaka-api](https://github.com/navikt/kaka-api), quality reviews | Kotlin | PostgreSQL | 0 | 92 | 92 NULL |
| [datamate](https://github.com/ModelEngine-Group/DataMate), data for AI models | Python | PostgreSQL | 0 | 24 | 21 NULL, 3 missing columns |
| [harness](https://github.com/harness/harness), code hosting | Go | PostgreSQL | 0 | 27 | 25 NULL, 2 `SET NULL` |
| [thingsboard](https://github.com/thingsboard/thingsboard), an IoT platform | Java | PostgreSQL | 0 | 23 | 23 NULL |
| [dolphinscheduler](https://github.com/apache/dolphinscheduler), a workflow scheduler | Java | PostgreSQL, MySQL | 0 | 9 | 9 size of a number |
| [zed](https://github.com/zed-industries/zed), the server of a code editor | Rust | PostgreSQL | 0 | 7 | 7 NULL |
| [authelia](https://github.com/authelia/authelia), a login server | Go | SQLite, MySQL | 0 | 7 | 7 NULL |
| [vaultwarden](https://github.com/dani-garcia/vaultwarden), a password server | Rust | PostgreSQL, SQLite, MySQL | 0 | 6 | 6 NULL |
| [db-gpt](https://github.com/eosphoros-ai/DB-GPT), agents for data | Python | MySQL | 0 | 9 | 5 NULL, 3 missing columns (the code adds one of them when it runs), 1 kind of value |
| [boundary](https://github.com/hashicorp/boundary), access to servers | Go | PostgreSQL | 0 | 5 | 5 size of a number |
| [nexent](https://github.com/ModelEngine-Group/nexent), agents | Python | PostgreSQL | 0 | 4 | 4 NULL |
| [brn](https://github.com/Brain-up/brn), hearing exercises | Kotlin | PostgreSQL | 0 | 2 | 2 NULL |
| [nl-kat](https://github.com/SSC-ICT-Innovatie/nl-kat-coordination), security checks | Python | PostgreSQL | 0 | 3 | 2 missing columns, 1 NULL. The SQL files are older than the models |
| [karakeep](https://github.com/karakeep-app/karakeep), bookmarks | TypeScript | SQLite | 0 | 1 | 1 NULL |
| [openremote](https://github.com/openremote/core), an IoT platform | Java | PostgreSQL | 0 | 1 | 1 size of a number |

In these, no rule has a type in the code that is read. They show that the linter can follow the tables and
reports no difference: [atuin](https://github.com/atuinsh/atuin), [cap](https://github.com/CapSoftware/Cap),
[codex](https://github.com/openai/codex), [conductor](https://github.com/conductor-oss/conductor),
[crates.io](https://github.com/rust-lang/crates.io), [gravitino](https://github.com/apache/gravitino),
[homarr](https://github.com/homarr-labs/homarr), [komga](https://github.com/gotson/komga),
[libretime](https://github.com/libretime/libretime) (only a `maybe` about a length),
[listmonk](https://github.com/knadh/listmonk), [openfga](https://github.com/openfga/openfga),
[openstatus](https://github.com/openstatusHQ/openstatus), [pocket-id](https://github.com/pocket-id/pocket-id),
[polaris](https://github.com/apache/polaris), [screenpipe](https://github.com/screenpipe/screenpipe),
[svix](https://github.com/svix/svix-webhooks), [tabby](https://github.com/TabbyML/tabby),
[temporal](https://github.com/temporalio/temporal), [trino-gateway](https://github.com/trinodb/trino-gateway),
[umami](https://github.com/umami-software/umami).

### Add a project

It has to be public, and its tables or its migrations have to be SQL files. Do not call a
difference a bug before the project has confirmed it. Add a folder with:

- `run.sh`: download the code at a fixed commit, and run the linter.
- `known.txt`, if it needs one: the file for `--known`.
- `result.txt`: the lines of the output that CI compares.
