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

Turn on rules that are off by default, by name or by group:

```sh
harper-cli lint --enable Slop,MarkCleanup README.md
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
- A fix that would also replace markup between its words, such as the `**` in `chalk **full**`, is not offered. The lint itself stays. A fix across a line break still joins the two lines of a comment or a quotation.

### Rules That Are Off by Default

Two groups of rules run only when you turn them on. In `harper-cli`, use `--enable` with rule names or with `Slop` and `MarkCleanup`. `--only` takes the same names, and since it names every rule that runs, `--enable` does not go with it. In `harper-ls`, set a rule to `true` under `linters`.

- **AI writing patterns** (`Slop`): 14 rules for the habits of text that a language model wrote and nobody edited. `SlopWords`, `SlopIntensifiers`, `SlopFillerPhrases`, `SlopOpeners`, `SlopPuffery`, `SlopJargon`, `SlopVagueAttribution`, `SlopSignposts` and `SlopFiction` flag words and phrases. `SlopContrast` flags "It's not X, it's Y", `SlopTrailingAnalysis` flags ", highlighting its importance", `SlopSelfAnsweredQuestion` flags "The result? Chaos.", `SlopRestatement` flags a statement that is said again as its own negative, as in "The edits keep away from the fixes and fall where the fixes do not reach", and `SlopDashes` flags em dashes beyond a few. The contrast, restatement and trailing-analysis rules recognize bounded word patterns rather than meaning. One such habit proves nothing about who wrote a text.
- **Mark cleanup** (`MarkCleanup`): `MarkInvisibleCharacters` flags characters without a visible form, such as a zero width space. `MarkOddSpaces` flags spaces that are not the ordinary one. `MarkLookalikeLetters` flags a word that mixes Latin letters with look-alike letters of another script. `MarkChatbotResidue` flags leftovers of a chatbot, such as `[cite: 1]` and `utm_source=chatgpt.com`, also in Markdown link addresses and HTML anchor `href` values.

`MarkWordChoice` is for a mark that a reader cannot see at all. A text generator can prefer, at each place, the words that a key picks from the few words before, and a program with the key finds the text again by counting. The rule offers another wording that means the same in ordinary use, such as "to" for "in order to", "isn't" for "is not" or "everybody" for "everyone", from a table of over 300 lines and patterns for short forms and for "that". Each change counts for the word itself and the few words after it, so the rule spaces its changes to reach as much of the text as it can. It leaves names, quotations, code and set phrases alone. A quotation is text in quotation marks or a Markdown block quotation, including a paragraph line that continues after `>` without repeating it.

`harper-cli lint --only MarkCleanup --fix notes.md` applies the fixes of the named rules and writes the file back. Text that has no file is printed, and several texts are printed in the order they were given, each ending with a line break. `--fix` needs `--only`. A file is replaced only once its new text is written in full, so a write that fails leaves it as it was. It keeps its permissions, on Unix its owner and group, and on Linux and Windows its access list. On Windows it also keeps its creation time and named data streams. Access lists on macOS and BSD are not copied. Where the new file cannot take the owner and group of the old one, the file is left as it was. A word can have a second meaning that the table of `MarkWordChoice` does not know, so read what it changed. An input that cannot be read ends the run with a failure after the other inputs are done. With `MarkWordChoice`, it then says how many words the changes reach and names the longest stretches that they do not reach:

```text
notes.md: 38 fixes applied: MarkWordChoice 38
notes.md: the changes reach 171 of 256 words (66%), counting the four tokens after each change. This is an estimate.
notes.md:9:290: 14 words in a row without a change
```

How much a text gives the rule to work with depends on how it is written. An essay with many connecting words came to 66%, and a terse technical README to 3%. A stretch that the rule does not reach keeps its mark until somebody rewords it, and only the holder of the key can count what is left.

### Unhaper

`harper-cli lint --unhaper notes.md` is the reverse of Harper: it puts a few small mistakes into a text. The name has a typo on purpose.

- **Typos**: "teh", "seperate", two letters that change places, a lost or doubled letter, the key next to the right one. A typo is never another word, and it keeps the first and the last letter of a word that has no well-known misspelling.
- **Slips**: "there" for "their", "its" for "it's", "dont", "the the", a lost comma.
- **Fillers**: "Well," or "Look," before a sentence, "actually" or "sort of" after "is", "are", "was" and "were", and ", honestly" or ", you know" before the period of a longer sentence. About one edit in four waits for a place that takes one.
- **Letters of another script that look the same**: by far the rarest, at most about one edit in 25.

About 3 words of a hundred get an edit. `--unhaper-rate` sets another number from 1 to 50, and `--seed` gives other edits for the same text. Names, quotations, Markdown block quotations including continued paragraph lines, code, headings and words joined by a hyphen or a period stay as they are. A file is written back in place, and text that has no file is printed, as with `--fix`. Such text is read as Markdown for the edits, so its code and headings stay as well.

With `--fix`, the edits go where the fixes do not reach: `harper-cli lint --only MarkCleanup --fix --unhaper notes.md`. A fix reaches the four tokens after it, and no edit is made there. On the essay above, the fixes and 3 edits at a rate of 10 reach 71% of the words, and 11 edits at a rate of 25 reach 76%. Harper finds most of these edits again, which is the joke.

### Command Line

- `harper-cli lint` reads HTML files, and knows the words in a Weirpack's dictionary and those that `harper-ls` saved for a file.
- Reports name a file by the path you gave, so files with the same name in different folders can be told apart.
- All lints of a text are in one report, in the order of the text.
- When a Weirpack is refused, the text is still checked with the others.

## Contributing

Pull requests are accepted from approved contributors. Open an issue that describes the proposed change; the maintainer reviews the issue and the GitHub account before approval. See [CONTRIBUTING](.github/CONTRIBUTING.md). This is to deal with the unsolicited advertisements and bot spam that now permeate the GitHub community.

## License

Licensed under **Apache-2.0**; see [LICENSE](LICENSE). Harper is by [Automattic](https://automattic.com/) and [its contributors](https://github.com/Automattic/harper/graphs/contributors). The sources of the data that orders spelling suggestions are in its [NOTICE](harper-context-ranker/data/NOTICE).
