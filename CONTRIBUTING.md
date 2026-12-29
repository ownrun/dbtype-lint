# Contributing

Before you open a pull request, run the checks:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

[CI](.github/workflows/ci.yml) also runs `cargo deny check` and the GitHub action itself.

## Releasing

In a pull request, change `version` in `Cargo.toml` and the version in `README.md`, then run
`cargo check` to update `Cargo.lock`. A test checks that the README matches.

After merging, CI tests main, creates the tag and the release, and lists the merged pull requests.
The release has binaries for Linux and macOS, and `source.sha256`. The action only takes a binary if that
hash is the one of its own source.

If a binary cannot be built, there is no release. The pull request with the new version builds only those for
Linux, and the release those for macOS too. GitHub sometimes has no free runner with macOS and cancels the
job after 20 minutes. Then run the failed jobs again.
Without a new version, nothing is released. Never move a tag that is already published.

GitHub has no documented way to automate the Marketplace. To show a release there, edit it on the
website and tick the box, but keep its tag.
