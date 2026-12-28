---
title: Reviewing Pull Requests
description: Download Harper build artifacts and test proposed changes locally when reviewing pull requests.
---

# Reviewing Pull Requests

There are a lot of individual components and artifacts that make up Harper.
How a patch gets reviewed depends significantly on which component or artifact it affects.
This page seeks to document the tooling available for downloading and testing patches on a local machine.

## Patches to `harper-core`

If a patch only affects a grammar rule, it should only be touching `harper-core`.
This means you can test the change using any Harper frontend (of which there are many).

### Testing Using Cargo and `harper-cli`

If you are testing `harper-core`, you can compile the patch using [Cargo](https://doc.rust-lang.org/cargo/) directly.

```bash
cargo install --git https://github.com/automattic/harper --branch <branch-name> <binary-artifact> --locked
```

For example, for [PR #445](https://github.com/Automattic/harper/pull/455), we can install the patched version of the `harper-cli` debug tool with the following command:

```bash
cargo install --git https://github.com/automattic/harper --branch somewhat-something harper-cli --locked
```

From there, you can run the tool on any file with `harper-cli lint <path>`.

