python_cmd := if os() == "windows" { "python" } else { "python3" }

default:
  @just --list

# Clean build artifacts
clean:
  cargo clean

# Format entire project
alias fmt := format
format:
  cargo fmt

# Run Rust formatting and linting.
check-rust: audit-dictionary
  #!/usr/bin/env bash
  set -eo pipefail

  cargo fmt -- --check
  cargo clippy -- -Dwarnings -D clippy::dbg_macro -D clippy::needless_raw_string_hashes

  cargo hack check --each-feature

# Perform format and type checking.
check: check-rust

# Perform full format and type checking, build all projects and run all tests. Run this before pushing your code.
precommit: check test
  #!/usr/bin/env bash
  set -eo pipefail

  echo Building binaries
  cargo build --all-targets -q

# Install `harper-cli` and `harper-ls` to your machine via `cargo`
install:
  cargo install --path harper-ls --locked
  cargo install --path harper-cli --locked

# Run `harper-cli` on the Harper repository
dogfood:
  #!/usr/bin/env bash
  cargo build --release

  if command -v fd &> /dev/null; then
    # Use fd if available (faster and more user-friendly)
    fd_cmd() { fd -e rs; }
  else
    # Fall back to find if fd is not installed
    fd_cmd() { find . -name "*.rs" -type f; }
  fi

  fd_cmd | while read -r file; do
    echo "Linting $file"
    ./target/release/harper-cli lint "$file"
  done

test-rust:
  echo Running all Rust tests
  cargo test -q

# Test everything.
test: test-rust

# Use `harper-cli` to parse a provided file and print out the resulting tokens.
parse file:
  cargo run --bin harper-cli -- parse {{file}}

# Lint provided inputs using Harper and print the results.
# The inputs can be files, directories, or a string on the command line.
# If no inputs are provided, lint stdin.
lint *inputs:
  cargo run --bin harper-cli -- lint {{inputs}}

# Show the spans of the parsed tokens overlapped in the provided file.
spans file:
  cargo run --bin harper-cli -- spans {{file}}

# Add a noun to Harper's curated dictionary.
alias add-noun := addnoun
addnoun noun:
  #!/usr/bin/env bash
  DICT_FILE=./harper-core/dictionary.dict

  cat $DICT_FILE | grep "^{{noun}}/"

  if [ $? -eq 0 ]
  then
    echo "That noun may already be in the dictionary."
    exit 0
  fi

  # 'g': possessive -'s suffix for both common and proper nouns
  flags='g'

  # If the first letter is uppercase, treat it as a proper noun
  if [[ "{{noun}}" =~ ^[A-Z] ]]; then
    # 'O': proper noun, usually no plural
    flags+='O'
  else
    # 'N': (common) singular noun, 'S': plural -(e)s
    flags+='NS'
  fi

  # Echo the noun with its flags to the dictionary file
  [[ -s $DICT_FILE && -n $(tail -c1 "$DICT_FILE") ]] && echo >> "$DICT_FILE"
  echo "{{noun}}/$flags" >> "$DICT_FILE"

# Search Harper's curated dictionary for a specific word
search-dict-for $word:
  #!/usr/bin/env bash
  if command -v rg > /dev/null; then
    cargo run --bin harper-cli -- words | rg -- "$word"
  else
    cargo run --bin harper-cli -- words | grep -- "$word"
  fi

# Find words in the user's `harper-ls/dictionary.txt` for words already in the curated dictionary.
user-dict-overlap:
  #!/usr/bin/env bash
  USER_DICT_FILE="$HOME/.config/harper-ls/dictionary.txt"

  while read -r line; do
    [ -n "$line" ] || continue
    just search-dict-for "$line" 2> /dev/null
  done < $USER_DICT_FILE

# Get the metadata associated with one or more words in Harper's dictionary as JSON.
get-metadata *words:
  cargo run --bin harper-cli -- metadata {{words}}

get-metadata-brief *words:
  cargo run --bin harper-cli -- metadata --brief {{words}}

# Get all the forms of a word using the affixes.
get-forms +words:
  cargo run --bin harper-cli -- forms {{words}}

# Get a random sample of words from Harper's dictionary and list all forms of each.
sample-forms count:
  #!/usr/bin/env bash
  set -eo pipefail
  DICT_FILE=./harper-core/dictionary.dict
  # USER_DICT_FILE="$HOME/.config/harper-ls/dictionary.txt"

  if [ "{{count}}" -eq 0 ]; then
    exit 0
  fi

  total_lines=$(wc -l < $DICT_FILE)

  # Cross-platform random line selection
  if command -v shuf >/dev/null 2>&1; then
    words=$(shuf -n "{{count}}" "$DICT_FILE")
  elif command -v jot >/dev/null 2>&1; then
    words=$(jot -r "{{count}}" 1 "$total_lines" | while read -r line_num; do \
      sed -n "$line_num"p "$DICT_FILE"; \
    done)
  else
    echo "Error: Neither 'shuf' nor 'jot' found. Cannot generate random words." >&2
    exit 1
  fi

  cargo run --bin harper-cli -- forms $words

bump-versions:
  #!/usr/bin/env bash
  set -eo pipefail

  # Include private workspace crates.
  cargo ws version --all --no-git-push --no-git-tag --force '*'

  just format

  lazygit

# Enter an infinite loop of property testing until a bug is found.
fuzz:
  #!/usr/bin/env bash

  while true
  do
      HARPER_PROPERTY_CASES=100000 cargo test
      if [[ x$? != x0 ]] ; then
          exit $?
      fi
  done

register-linter module name:
  #!/usr/bin/env bash

  D="{{justfile_directory()}}/harper-core/src/linting"

  sed -i "/^mod an_a;/a mod {{module}};" "$D/mod.rs"
  sed -i "/^use super::an_a::AnA;/a use super::{{module}}::{{name}};" "$D/lint_group/mod.rs"
  sed -i "/insert_expr_rule!(ChockFull);/a \ \ \ \ \ \ \ \ insert_expr_rule!({{name}});" "$D/lint_group/mod.rs"
  just format

# Print annotations and their descriptions from annotations.json
alias print-affixes := print-annotations
alias get-annotations := print-annotations
alias list-annotations := print-annotations
alias show-annotations := print-annotations
print-annotations:
  {{python_cmd}} scripts/just_helpers.py print-annotations

# Get the most recent changes to the curated dictionary. Includes an optional argument to specify the number of commits to look back. Defaults to 1.
newest-dict-changes *numCommits:
  {{python_cmd}} scripts/just_helpers.py newest-dict-changes '{{numCommits}}'

# Print the input string or file with nominal phrases highlighted. These are generated using Harper's chunker.
alias get-nominal-phrases := get-nps
alias get-noun-phrases := get-nps
get-nps text:
  cargo run --bin harper-cli -- nominal-phrases "{{text}}"

# Suggest annotations for a potential new property annotation
suggest-annotation input:
  {{python_cmd}} scripts/just_helpers.py suggest-annotation '{{input}}'

# Audit the curated dictionary for any issues.
alias audit-dict := audit-dictionary
audit-dictionary DIR="harper-core":
  cargo run --bin harper-cli -- audit-dictionary {{DIR}}

alias test-snapshots := run-snapshots
alias test-pos-tagger := run-snapshots
alias test-pos-tags := run-snapshots
alias test-pos-tagging := run-snapshots
run-snapshots:
  #!/usr/bin/env bash
  set -eo pipefail

  cd harper-core
  cargo test -- test_pos_tagger test_most_lints

# list configuration groups by label and description, with settings if mode is verbose
ls-config mode="brief":
  {{python_cmd}} scripts/just_helpers.py ls-config "{{mode}}"

# Search configuration groups for substring in label or description
grep-config query:
  {{python_cmd}} scripts/just_helpers.py grep-config '{{query}}'

# Run the native allocation profiler for spell-check operations.
alias alloc-prof := alloc-profile
alloc-profile:
  cargo run --example alloc_profile -p harper-core --release

# Run native benchmarks.
bench:
  cargo bench

# search configuration group settings for substring in name
grep-config-settings query:
  {{python_cmd}} scripts/just_helpers.py grep-config-settings '{{query}}'

# Sort nested child settings in default_config.json by name
sort-config-settings:
  {{python_cmd}} scripts/just_helpers.py sort-config-settings
