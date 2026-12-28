# Examples

Each folder is a small project with one difference to find. `output.txt` is what the linter prints,
and a test keeps it up to date. Run one from its folder:

```sh
cd examples/columns
dbtype-lint --sql schema.sql --rust src --verbose
```

| Folder | Shows |
| --- | --- |
| [types](types) | SQL types and Rust types with the same name: a pattern, a length and an enum |
| [columns](columns) | Columns with a `CHECK`, compared with the type of the struct field |
| [numbers](numbers) | Whole numbers and bytes |
| [links](links) | A struct that holds plain texts, so `known.txt` names the types. Add `--known known.txt` |

[projects](../projects) has the same for whole public projects.
