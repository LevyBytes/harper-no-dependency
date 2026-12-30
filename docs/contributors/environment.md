# Set Up Your Environment

The build and the tests need [Rust](https://rustup.rs/) (latest stable) and a linker: the Visual Studio C++ Build Tools on Windows, or `gcc` or `clang` on Linux.

```bash
cargo test --workspace --all-features
```

The [`justfile`](../../justfile) at the root of the repository has recipes for common work. They need [`just`](https://github.com/casey/just) and `bash`. Some need one more program:

- Python 3.7 or later, for the recipes that print or sort the settings and the dictionary's annotations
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
