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
| [demo-links](demo-links) | A struct that holds plain texts, so `known.txt` names the types. |

## Public projects

The other folders are for public projects. Their `run.sh` first downloads the code at a fixed commit
to the folder `code`, only the parts that the linter reads, and never runs it. It needs Git 2.49.

`result.txt` has the result without the lines of code, and CI checks that it stays the same. A change
in the linter that breaks real code shows up here.

| Project | Result |
| --- | --- |
| [nautilus_trader](https://github.com/nautechsystems/nautilus_trader), a trading engine | 9 of its 11 enum types match. One differs: SQL still has `NO_TRAILING_OFFSET`, which is no variant in Rust. One enum has texts that the linter cannot tell |
| [scryer](https://github.com/scryer-media/scryer), a media manager | 7 columns in three migrations match. One differs: `replacement_imported` is only in Rust. That is on purpose, because the code never stores it |

Both differences are harmless. They show what the linter finds, and are no bug reports.

### Add a project

It has to be public, and its tables have to be in files as they are now. Add a folder with:

- `run.sh`: download the code at a fixed commit, and run the linter.
- `known.txt`, if it needs one: the file for `--known`.
- `result.txt`: the lines of the output that CI compares. Add the folder to `ci.yml` too.
