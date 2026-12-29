# Harper No Dependency

<p align="center"><img src=".github/readme-banner.svg" width="400" alt="The Harper logo: round glasses and two eyebrows"></p>

A fork of [Harper](https://github.com/Automattic/harper), the offline, privacy-first English grammar checker by Automattic, with zero dependencies. Everything it is built from is Rust code in this repository, so there are no outside packages to patch for CVEs.

For what Harper is and how it started, see the [upstream README](https://github.com/Automattic/harper#readme).

## Contents

| Part | Description |
| --- | --- |
| [harper-ls](docs/integrations/language-server.md) | Language server for [Visual Studio Code](docs/integrations/visual-studio-code.md), [Neovim](docs/integrations/neovim.md), [Helix](docs/integrations/helix.md), [Emacs](docs/integrations/emacs.md), [Sublime Text](docs/integrations/sublime-text.md) and [Zed](docs/integrations/zed.md) |
| [harper-cli](harper-cli/README.md) | Checks text and files from the command line |
| [harper-core](harper-core/README.md) | The grammar checker as a Rust library |
| [Weir](docs/weir.md) | The language for writing your own rules |

It reads Markdown, HTML, LaTeX, Typst, AsciiDoc, Org Mode, Git commit messages and the comments in source code. The language server page has the [full list](docs/integrations/language-server.md#supported-languages).

Harper's browser extensions, its other plugins and `harper.js` are in the upstream repository.

## Installation

**Requirements:** [Rust](https://rustup.rs/) (latest stable) and [Git](https://git-scm.com/downloads). Rust also needs a linker: the Visual Studio C++ Build Tools on Windows, which its installer offers, or `gcc` or `clang` on Linux.

```sh
cargo install --locked --git https://github.com/LevyBytes/harper-no-dependency harper-ls harper-cli
```

This builds both programs and puts them in `~/.cargo/bin`.

## Usage

Check a file, the files in a folder or a sentence:

```sh
harper-cli lint README.md
```

```sh
harper-cli lint docs
```

```sh
harper-cli lint --dialect British "The color of an test"
```

List every rule with its description:

```sh
harper-cli config
```

To check as you type, connect `harper-ls` to your editor with the pages linked under Contents.

## Differences from Upstream

### Zero Dependencies

`Cargo.lock` lists only the packages of this repository, and the [Checks](.github/workflows/checks.yml) workflow fails if one from outside is added. A build downloads no packages and compiles no C code. These crates do the work instead:

| Crate | Provides |
| --- | --- |
| `harper-json` | Reading and writing JSON |
| `harper-deflate` | DEFLATE, gzip and CRC-32 |
| `harper-markdown` | CommonMark and GitHub Flavored Markdown |
| `harper-scanner` | The cursor that the readers of source code and documents are built on |
| `harper-args` | Command line arguments and help |
| `harper-collections` | Hash tables, ordered maps, short vectors, a cache and iterator methods |
| `harper-parallel` | Work on several threads |
| `harper-derive`, `harper-paste` | Macros |
| `harper-error` | Errors with their causes |
| `harper-os` | Folders for settings and data, and opening links |
| `harper-bench`, `harper-tempdir` | Benchmarks and temporary folders for tests |

### Security

- Links in a document open only if they are `http` or `https`, and without a command shell.
- Weirpacks, the ZIP archives that hold rules, are checked before they are unpacked and have a size limit.
- A Weir rule that is cut short, nested too deeply or too costly to match gives an error.

### Windows

- The dictionary and the ignored lints of a single file are saved in the folders you set.
- Documents on network shares and in WSL work like local ones.
- Paths in the settings can start with `~\`.

### Documents and Source Code

- Comments are found in source files that do not parse, such as C and C++ headers full of macros.
- Haddock comments in Haskell are checked.
- In HTML, text such as `AT&T` is read as one piece.
- In AsciiDoc, code, anchors and macros are left out.
- In commit messages, `fixup!`, `squash!` and `amend!` are left out, and a line such as `Note: ...` is checked unless it is one of the trailers at the end.

### Command Line

- `harper-cli lint` reads HTML files, and knows the words in a Weirpack's dictionary and those that `harper-ls` saved for a file.
- Reports name a file by the path you gave, so files with the same name in different folders can be told apart.
- All lints of a text are in one report, in the order of the text.
- When a Weirpack is refused, the text is still checked with the others.

## Contributing

Pull requests are accepted from approved contributors. Open an issue that describes the proposed change; the maintainer reviews the issue and the GitHub account before approval. See [CONTRIBUTING](.github/CONTRIBUTING.md). This is to deal with the unsolicited advertisements and bot spam that now permeate the GitHub community.

## License

Licensed under **Apache-2.0**; see [LICENSE](LICENSE). Harper is by [Automattic](https://automattic.com/) and [its contributors](https://github.com/Automattic/harper/graphs/contributors). The sources of the data that orders spelling suggestions are in its [NOTICE](harper-context-ranker/data/NOTICE).
