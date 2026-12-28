# `harper-comments`

This crate allows Harper to locate the comments, and the names, in the source code of a wide variety of programming languages.
The languages are described in `src/languages/tables.rs`, and `src/languages/literals.rs` reads what is special in some of them.
For a new language, add it to both `tables.rs` and `CommentParser::filename_to_filetype`, and a file with its name to `tests/comment_sources`.
It also has purpose-built parsers for the structured comments of a number of languages, including Go.
These additional parsers are available through the `CommentParser` and are enabled automatically through there.
