# `harper-cli`

Checks text and files from the command line, such as in continuous integration. For a folder, it checks the files directly in it. It also has commands to look at tokens, words and rules while working on Harper.

```sh
harper-cli lint README.md docs
```

- `--format json` and `--format compact` give output for other programs.
- `--only` and `--ignore` take the names of rules, separated by commas. `harper-cli config` lists them.
- `--dialect` sets the dialect of English.
- `--weirpacks` loads the rules of a [Weirpack](../docs/weir.md#weirpacks).

The exit status is 0 when there are no lints and 1 when there are.

`harper-cli help` lists the other commands.
