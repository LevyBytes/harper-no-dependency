# `harper-cli`

Checks text and files from the command line, such as in continuous integration. For a folder, it checks the files directly in it. It also has commands to look at tokens, words and rules while working on Harper.

```sh
harper-cli lint README.md docs
```

- `--format json` and `--format compact` give output for other programs.
- `--only` and `--ignore` take the names of rules, separated by commas. `harper-cli config` lists them.
- An unknown name in `--only` is an error. `--file path` requires a file and can be repeated. JSON results keep inputs, including `--file`, in command-line order. Parallel textual reports can print in a different order; use `--no-parallel` to process and print them in command-line order. A missing path with a recognizable file suffix is also treated as a file; use a prose sentence or stdin for literal text.
- `--quiet` suppresses dictionary notes. Compact findings are printed in line and column order within each input.
- `--dialect` sets the dialect of English.
- `--weirpacks` loads the rules of a [Weirpack](../docs/weir.md#weirpacks).

The exit status is 0 when there are no lints or input errors and 1 when findings or unreadable inputs are reported.

`harper-cli help` lists the other commands.
