# `harper-core`

The grammar checker of Harper as a Rust library. It has no dependencies outside this repository.

Add it to a project's `Cargo.toml`:

```toml
[dependencies]
harper-core = { git = "https://github.com/LevyBytes/harper-no-dependency" }
```

`cargo doc -p harper-core --open` builds the documentation.

## Example

```rust
use harper_core::linting::{LintGroup, Linter};
use harper_core::parsers::PlainEnglish;
use harper_core::spell::FstDictionary;
use harper_core::{Dialect, Document};

let text = "This is an test.";
let parser = PlainEnglish;

let document = Document::new_curated(text, &parser);

let dict = FstDictionary::curated();
let mut linter = LintGroup::new_curated(dict, Dialect::American);

let lints = linter.lint(&document);

for lint in lints {
    println!("{:?}", lint);
}
```

## Features

All of them are on by default.

- `concurrent`: thread-safe types (`Arc` instead of `Rc`).
- `thesaurus`: synonyms.
- `context-ranking`: orders spelling suggestions by the words around the misspelled one.
