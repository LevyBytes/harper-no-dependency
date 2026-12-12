<!-- coderabbit-ai-generated:v1 -->

# Vendored Tree-sitter Wasm standard library

`STDLIB_WASM` in [wasm-stdlib.h](wasm-stdlib.h) comes from
`tree-sitter-0.25.10/src/wasm/wasm-stdlib.h` in the published
[Tree-sitter 0.25.10 crate](https://static.crates.io/crates/tree-sitter/tree-sitter-0.25.10.crate).
The Wasm store loads these embedded bytes. Editing [stdlib.c](stdlib.c) alone
does not update the shipped module.

- **Replace from a release:** Extract `src/wasm/wasm-stdlib.h` from the
  matching `tree-sitter-<version>.crate` archive (under its versioned top-level
  directory). Copy the byte array and its length into the vendored header. Use
  the matching `stdlib.c` and `stdlib-symbols.txt` from the same archive and
  update the provenance above if the version changes.
- **Regenerate after a source change:** In a full checkout of upstream
  Tree-sitter at the matching tag (`v0.25.10` for this crate), apply the source
  and symbol list changes under `lib/src/wasm/`. Run
  [`cargo xtask build-wasm-stdlib`](https://github.com/tree-sitter/tree-sitter/blob/v0.25.10/xtask/src/build_wasm.rs)
  from that checkout's root with Docker and `xxd` available. It uses the WASI
  SDK container and writes `lib/src/wasm/wasm-stdlib.h`. Copy the generated
  initializer and length into this vendored header, keeping the
  `STDLIB_WASM` and `STDLIB_WASM_LEN` names and the
  `TREE_SITTER_FEATURE_WASM` guard.

After either update, run this from the Harper repository root with Node.js.
It compiles the embedded bytes and checks their length and function exports.
The shipped module exports `__wasm_call_ctors`, `_start`, and `reset_heap`
in addition to the scanner functions in `stdlib-symbols.txt`. Non-function
exports such as the `__stack_pointer` global are outside this comparison.

```sh
node <<'JS'
const assert = require('node:assert/strict');
const fs = require('node:fs');
const dir = 'third_party/tree-sitter/src/wasm';
const header = fs.readFileSync(`${dir}/wasm-stdlib.h`, 'utf8');
const array = header.match(/\bSTDLIB_WASM\[\]\s*=\s*\{([^}]+)\}/);
const length = header.match(/\bSTDLIB_WASM_LEN\s*=\s*(\d+)\s*;/);
assert.ok(array && length, 'Expected embedded Wasm array and length');
const bytes = Buffer.from((array[1].match(/0x[0-9a-f]{2}\b/gi) || []).map(Number));
assert.equal(bytes.length, Number(length[1]), 'Embedded Wasm length');
const actual = WebAssembly.Module.exports(new WebAssembly.Module(bytes))
  .filter(({ kind }) => kind === 'function')
  .map(({ name }) => name)
  .sort();
const expected = fs.readFileSync(`${dir}/stdlib-symbols.txt`, 'utf8')
  .trim().split(/\r?\n/).map(line => JSON.parse(line.trim().replace(/,$/, '')));
expected.push('__wasm_call_ctors', '_start', 'reset_heap');
assert.deepEqual(actual, expected.sort(), 'Embedded Wasm function exports');
JS
```
