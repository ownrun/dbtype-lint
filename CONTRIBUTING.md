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
Without a new version, nothing is released. Never move a tag that is already published.

GitHub has no documented way to automate the Marketplace. To show a release there, edit it on the
website and tick the box, but keep its tag.
