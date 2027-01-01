# Scripts and rules

Vlie embeds a Starlark scripting and extension engine for processor
extensions, multi-step workspace queries, and validated source
transforms, plus a WebAssembly Component Model runtime for binary
extension packs.

## Query the workspace with Starlark

A Starlark script reads declarations, references, callers, types, hover
text, and diagnostics in one run. By default it is read-only: the last
expression prints to stdout as JSON, and `print` goes to stderr.

Discover the script API directly from `vlie` without a synced or trusted
workspace:

```sh
vlie eval "api()"
vlie eval "api('ws.find')"
vlie eval "api(search = 'callers')"
vlie eval "api('TypeAliasDecl')"
```

The
[script API reference](https://github.com/vlie-dev/vlie/blob/main/crates/ext/vlie-script-api/reference.md)
contains the same documentation.

Run inline queries or scripts against a workspace:

```sh
vlie eval "[c.declaration.target for c in workspace.find('p.Shape#area').items[0].callers().items]"
vlie run deprecated-callers --arg "files=src/main/**"
vlie run path/to/script.star
```

- `deprecated-callers` is bundled and lists callers of Java and Kotlin
  `@Deprecated` methods and functions.
- Scripts accept `--base <REF>` to analyze a Git ref without creating a
  worktree, and
  `workspace.diagnostics(overlays = [{"path": "src/A.java", "text": "..."}])`
  to check proposed edits in memory.

## Packaged extensions and transforms

Package custom scripts, processor extensions, or transforms under
`.vlie/extensions/<dir>/` with a `vlie-extension.toml` manifest
declaring their name and arguments. Workspace extensions run once you
trust the workspace. Processor extensions support API 2.0 and 1.5
manifest compatibility, so existing Java plugins continue to load with
their original manifests. See the
[extension specification](https://github.com/vlie-dev/vlie/blob/main/project/specs/SPC-0330-starlark-extension-engine.md#scripts)
for the manifest schema and host calls.

A packaged transform declares `kinds = ["transform"]` and a
`[transform]` table (for example
`applies_to = ["com.acme.Clock.now", "src/generated/**/*.kt"]`). File
enumeration and bulk diagnostics skip files unless a path glob matches
or the file may mention the qualified name's last segment (list both
spellings when a Java accessor and Kotlin property differ, such as
`getNow` and `now`).

A transform defines `main(ctx, args)` returning `ctx.edits` using the
experimental edit primitives (`api("edits")`) for semantic renames,
package moves, imports, and edits to host-issued locations.

Run the bundled `replace-deprecated-call` transform (see its
[example sources](https://github.com/vlie-dev/vlie/blob/main/tests/fixtures/transforms/replace-deprecated-call/)):

```sh
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now --diff preview.patch
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now --apply
```

- `vlie run` previews a unified diff by default; use `--diff <FILE>`
  when the diff exceeds the 60,000-character stdout limit.
- `--apply` writes atomically after origin and semantic checks
  (`--allow-dirty` permits uncommitted files or non-Git workspaces;
  unsaved editor buffers are still refused).
- Both CLI and MCP `vlie_eval` refuse transforms that introduce new
  error-level diagnostics in touched, created, or dependent files.

## Transactional edits (`tx`)

Inline `vlie eval` and packaged scripts can also stage semantic edits on
`tx` (`vlie eval "api('tx')"`):

```sh
vlie eval --mode dry-run --format json "tx.rename_symbol('p.Shape#area', 'surface')"
vlie eval --mode commit --verify no_new_errors --format json \
  "tx.change_signature('p.Shape#area', name='surface', parameters=['#0', 'boolean exact = true'])"
```

- `--mode`: `read-only` (default, refuses `tx` calls), `dry-run`
  (previews changes), or `commit` (writes atomically in a trusted
  workspace; requires `--allow-dirty` for uncommitted files).
- `--verify`: `none` (structural checks only), `parse_ok` (default,
  checks syntax), or `no_new_errors` (compares staged edits against
  baseline errors, returns `tx.diagnostics_delta` with `fixed` and
  `introduced`, and rolls back without writing if any new error
  appears).
- After any `tx` call, subsequent `ws` reads and `tx.check()` in the
  same script observe the staged text without touching disk.
- Available operations include `tx.rename_symbol`, `tx.change_signature`
  (Java methods/constructors across Java and Kotlin callers), and
  `tx.add_parameter` (defaulted Kotlin parameters). Multiple calls in
  one evaluation land atomically or not at all.
- When an editor is attached to `vlied`, `commit` applies edits to open
  buffers via versioned `workspace/applyEdit` and writes remaining files
  to disk (refusing unsupported or independent unsaved buffers; CLI
  commits report divergent editor text on stderr as
  `text_source=overlay`).
- `--apply` and `--diff` apply only to packaged transforms and are
  separate from `--mode`.

## Budgets, repository rules, and WebAssembly extensions

Configure Starlark work, heap, and time budgets in the `[starlark]`
table of `.vlie.toml`. The same table configures `rule_dirs` (default
`[".vlie/rules"]`) for discovering repository `*.star` rule files
(repository rules do not yet run during `vlie check` or `vlie lsp`).

Vlie also includes a WebAssembly Component Model runtime for pinned
binary extension packs, executing through a versioned WIT interface
under deterministic fuel and memory limits. See the
[extension interface specification](https://github.com/vlie-dev/vlie/blob/main/project/specs/SPC-0333-extension-interface.md).
