# Contributing

Before you open a pull request, run the checks:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

[CI](.github/workflows/ci.yml) also runs `cargo deny check` and the GitHub action itself.

## Releasing

1. In a pull request, change `version` in `Cargo.toml` and the version in `README.md`, then run
   `cargo check` to update `Cargo.lock`. A test checks that the README matches.
2. After merging, tag `main`:

   ```sh
   git switch main && git pull
   git tag -s vX.Y.Z -m "dbtype-lint X.Y.Z" && git push origin vX.Y.Z
   ```

CI then creates the release and lists the merged pull requests. To show it on the GitHub
Marketplace, edit the release and tick the box, but keep its tag. Never move a tag that is
already published.
