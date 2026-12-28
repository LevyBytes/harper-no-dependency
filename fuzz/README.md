# Fuzzing

This program looks for texts that make one of Harper's parsers panic, hang, or give a token outside of the text.
It takes the documents of Harper's tests, changes them at random, and parses the results.

```bash
cargo run --profile fuzz -p fuzz -- typst
cargo run --profile fuzz -p fuzz -- comments --language rust --seconds 600
cargo run --profile fuzz -p fuzz -- markdown path/to/more/documents
```

The `fuzz` profile is as fast as a release, and also finds arithmetic that overflows.
Run `cargo run -p fuzz -- --help` for all formats and options.

When a text fails, the program shortens it, prints it, and ends with the exit code 1.
The same `--seed` gives the same texts, and another one gives others.

## Adding a format

Add it to `Format` and `parser` in `src/main.rs`.
What means something in the format can be added to `MARKS` in `src/change.rs`.
