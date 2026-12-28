# Visual Studio Code

The [Harper extension](https://marketplace.visualstudio.com/items?itemName=elijah-potter.harper) for Visual Studio Code comes with upstream's `harper-ls`. Its `harper.path` setting makes it run the one of this fork. The extension is also in the [Open VSX Registry](https://open-vsx.org/extension/elijah-potter/harper) for editors such as VSCodium and Windsurf.

## Installation

1. [Install `harper-ls`](./language-server.md#installation).
2. Install the extension:

   ```sh
   code --install-extension elijah-potter.harper
   ```

3. Open the settings, search for `harper.path` and enter the full path of `harper-ls`, such as `C:\Users\<name>\.cargo\bin\harper-ls.exe` on Windows or `/home/<name>/.cargo/bin/harper-ls` on Linux.
4. Run **Developer: Reload Window** from the Command Palette.

## Commands

| Command | ID | Description |
| --- | --- | --- |
| Harper: Restart Language Server | `harper.languageserver.restart` | Restarts `harper-ls` |

## Settings

The other settings, such as which rules to use, are in the Settings editor under "Harper". The [configuration section](./language-server.md#configuration) of the language server page describes them.

[Dictionaries](./language-server.md#dictionaries), [code actions](./language-server.md#code-actions) and [ignore comments](./language-server.md#ignore-comments) work as described there.
