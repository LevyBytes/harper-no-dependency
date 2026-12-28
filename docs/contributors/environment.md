---
title: Set Up Your Environment
description: Set up the Rust and optional Nix tools needed to build and develop Harper components.
---

# Set Up Your Environment

Depending on what you're wanting to work on within the Harper repo, you may not need to set up every aspect of the environment described on this page.
For example, if you only intend to work on the core grammar engine, `harper-ls`, or `harper-cli`, you only need `cargo` installed.
In that case, Harper follows all of the standard conventions for Rust projects, so any existing Rust knowledge will apply.

To use _all_ the tooling we use to build and debug Harper, you'll need the following programs available in your `$PATH`.
Please read the manuals for each tool for instructions on how to install it.
For Nix users, we provide a [Nix development shell](#Nix-development-shell) to setup all the necessary tooling automatically.

- [`just`](https://github.com/casey/just)
- `bash`
- [`cargo`](https://www.rust-lang.org/) (we develop against the latest version of Rust)
- `node`, for the `just` recipes that print or sort the settings and the dictionary's annotations
- `grep`
- [`cargo-hack`](https://github.com/taiki-e/cargo-hack?tab=readme-ov-file#installation)

We develop a set of tools, accessible via `just`, to build and debug Harper's algorithm (otherwise known as `harper-core`) and its programs.
The source code is in the `justfile` [at the root of the repository](https://github.com/Automattic/harper/blob/master/justfile).
To see all the tools in the toolbox, run:

```bash
just --list
```

## Nix development shell

If you use [nix-direnv](https://github.com/nix-community/nix-direnv), the shell will be loaded automatically when you change into the project directory.

Otherwise, run:

```bash
nix develop
```

This will start a bash shell that provides the build environment with everything you need to start contributing!
