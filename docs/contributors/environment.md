# Set Up Your Environment

[Rust](https://rustup.rs/) (latest stable) is all that the build and the tests need:

```bash
cargo test --workspace --all-features
```

The [`justfile`](../../justfile) at the root of the repository has recipes for common work. They need [`just`](https://github.com/casey/just) and `bash`. Some need one more program:

- `node`, for the recipes that print or sort the settings and the dictionary's annotations
- [`cargo-hack`](https://github.com/taiki-e/cargo-hack#installation), for `just check`

To list the recipes, run:

```bash
just --list
```

## Nix Development Shell

If you use [nix-direnv](https://github.com/nix-community/nix-direnv), the shell is loaded when you change into the project directory. Otherwise, run:

```bash
nix develop
```
