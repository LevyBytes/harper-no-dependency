# Author a Rule

A rule finds one kind of error in a text and suggests corrections. Where it goes depends on the error:

| Error | Place of the rule |
| --- | --- |
| A phrase or a pattern of words | A Weir file in `harper-core/src/linting/weir_rules` |
| Several forms of one phrase, each with its own correction | `harper-core/src/linting/phrase_set_corrections/mod.rs` |
| The capitalization of a name of several words | `harper-core/proper_noun_rules.json` |
| Anything else | A Rust module in `harper-core/src/linting` |

## Weir

The [Weir page](../weir.md) describes the language. A file such as `RuleName.weir` is one rule named `RuleName`:

```plaintext
expr main (along time)

let message "Use `a long time` for referring to a duration of time."
let description "Corrects `along time` to `a long time`."
let kind "Grammar"
let becomes "a long time"

test "along time" "a long time"
```

Rules that share one setting go into a folder: `RuleName/Singular.weir` and `RuleName/Plural.weir` run on their own, and users see one rule named `RuleName`.

## Phrase Sets

`add_1_to_1_mappings` takes pairs of one wrong and one correct phrase:

```rust
"Ado" => (
    &[
        ("further adieu", "further ado"),
        ("much adieu", "much ado"),
    ],
    "Don't confuse the French/German `adieu`, meaning `farewell`, with the English `ado`, meaning `fuss`.",
    "Corrects `adieu` to `ado`.",
    LintKind::Eggcorn
),
```

`add_many_to_many_mappings` takes several of each:

```rust
"AwaitFor" => (
    &[
        (&["await for"], &["await", "wait for"]),
        (&["awaited for"], &["awaited", "waited for"]),
    ],
    "`Await` and `for` are redundant when used together - use one or the other",
    "Suggests using either `await` or `wait for` but not both, as they express the same meaning.",
    LintKind::Redundancy
),
```

## Names

An entry in `proper_noun_rules.json` has the correct capitalization of each name and a description:

```json
"TumblrNames": {
	"canonical": ["Tumblr Blaze", "Tumblr Pro", "Tumblr Live"],
	"description": "Ensure proper capitalization of Tumblr-related terms."
}
```

## Rust

Most rules in Rust implement [`ExprLinter`](../../harper-core/src/linting/expr_linter.rs): an expression describes the tokens to look for, and a function turns each match into a lint.

1. Copy [expr_linter_skeleton.rs](../../harper-core/expr_linter_skeleton.rs) to `harper-core/src/linting/my_rule.rs`. [expr_linter_skeleton_commented.rs](../../harper-core/expr_linter_skeleton_commented.rs) is the same with explanations.
2. Rename `ExprLinterSkeleton` to `MyRule`.
3. Add `mod my_rule;` to `harper-core/src/linting/mod.rs`.
4. In `harper-core/src/linting/lint_group/mod.rs`, add `use super::my_rule::MyRule;` at the top and `insert_expr_rule!(MyRule);` to the list of rules.
5. Write the expression, the lint and the tests, and remove the `eprintln!` of the skeleton.

`just register-linter my_rule MyRule` does steps 3 and 4.

A rule that implements [`Linter`](../../harper-core/src/linting/mod.rs) itself is added with `insert_struct_rule!`. The macros next to it are for rules that need the dictionary or the dialect.

## Default Settings

Add every new rule to `harper-core/default_config.json`, with `true` if it is on by default. A test fails if a rule is missing there.

## Test the Rule

Run the tests of one rule from `harper-core` by a part of their names:

```bash
cargo test my_rule
```

Run the tests in a Weir file:

```bash
cargo run --bin harper-cli -- test harper-core/src/linting/weir_rules/RuleName.weir
```

Check a text with one rule only:

```bash
cargo run --bin harper-cli -- lint --only MyRule test.md
```

If two lints overlap, only the first is shown. `--keep-overlapping-lints` shows both.
