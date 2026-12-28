# Contributing to Harper No Dependency

Pull requests are accepted from approved contributors only.

1. Open an issue that describes the fix or feature your pull request would make: what Harper reports or misses, a text or file that shows it, and the result it should give.
2. The maintainer reviews the issue and your GitHub account, then replies in the issue to approve or decline.
3. Once approved, open a pull request that links the issue, with these passing:

   ```sh
   cargo fmt --all --check
   ```

   ```sh
   cargo clippy --workspace --all-features -- -D warnings -D clippy::dbg_macro -D clippy::needless_raw_string_hashes
   ```

   ```sh
   cargo test --workspace --all-features
   ```

Harper No Dependency takes no package from outside this repository, and the [Checks](workflows/checks.yml) workflow fails if one is added.

New maintainers are approved the same way: open an issue, and the maintainer reviews it and your GitHub account.

## Guides

- [Set up your environment](../docs/contributors/environment.md)
- [Architecture](../docs/contributors/architecture.md)
- [Author a rule](../docs/contributors/author-a-rule.md)
- [Update the dictionary](../docs/contributors/dictionary.md)
- [Brill tagging](../docs/contributors/brill.md)
- [Local statistics](../docs/contributors/local-stats.md)
