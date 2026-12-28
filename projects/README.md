# Public projects

The linter runs on these projects, each at a fixed commit. `result.txt` is the result, and CI checks
that it stays the same. A change in the linter that breaks real code shows up here.

```sh
projects/check.sh          # all of them
projects/check.sh scryer   # only one
```

The script downloads only the files that it reads, to `target/projects`. It never builds or runs
their code. Nothing of it is copied into this repository.

| Project | Result |
| --- | --- |
| [nautilus_trader](https://github.com/nautechsystems/nautilus_trader), a trading engine | 9 of its 11 enum types match. One differs: SQL still has `NO_TRAILING_OFFSET`, which is no variant in Rust. One enum has texts that the linter cannot tell |
| [scryer](https://github.com/scryer-media/scryer), a media manager | 7 columns in three migrations match. One differs: `replacement_imported` is only in Rust. That is on purpose, because the code never stores it |

Both differences are harmless. They show what the linter finds, and are no bug reports.

## Add a project

It has to be public, and its tables have to be in files as they are now. Add a folder with:

- `project.sh`: the repository, the commit, and the paths for `--sql` and `--rust`.
- `known.txt`, if it needs one: the file for `--known`.
- `result.txt`: run the script, read the result, and copy it from `target/projects`.
