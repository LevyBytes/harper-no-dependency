# Architecture

Harper finds grammatical and spelling errors in English text and suggests corrections. An error with its corrections is called a lint.

## The Way of a Text

1. A [`Parser`](../../harper-core/src/parsers/mod.rs) turns the text into tokens. The parsers for other formats, such as [Markdown](../../harper-core/src/parsers/markdown.rs), first find the English in a file.
2. A [`Document`](../../harper-core/src/document.rs) holds the tokens and what the dictionary knows about each word. [`TokenStringExt`](../../harper-core/src/token_string_ext.rs) has the methods to query them.
3. Each [`Linter`](../../harper-core/src/linting/mod.rs) looks for one kind of error in the document and returns its lints. A [`LintGroup`](../../harper-core/src/linting/lint_group/mod.rs) holds all of them with their settings.

## Crates

| Crate | Holds |
| --- | --- |
| `harper-core` | The grammar checker: tokens, dictionary, rules and the Weir language |
| `harper-ls` | The [language server](../integrations/language-server.md) |
| `harper-cli` | The command line program |
| `harper-comments` | The comments and names in source code |
| `harper-asciidoc`, `harper-git-commit`, `harper-html`, `harper-ink`, `harper-jjdescription`, `harper-literate-haskell`, `harper-python`, `harper-tex`, `harper-typst` | A parser for each format |
| `harper-dictionary-wordlist` | Dictionaries made from word lists |
| `harper-pos-utils`, `harper-brill` | [Part-of-speech tagging](brill.md) and noun phrases, with their trained models |
| `harper-context-ranker`, `harper-thesaurus` | The order of spelling suggestions, and synonyms |
| `harper-stats` | [Local statistics](local-stats.md) |
| `fuzz` | A program that looks for texts that make a parser fail |

The crates that take the place of outside packages are listed in the [README](../../README.md#zero-dependencies).
