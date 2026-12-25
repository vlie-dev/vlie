# Vlie for Zed

The extension starts `vlie lsp` for Java (`.java`) and Kotlin (`.kt`,
`.kts`) files. It is a dev extension for now: run
`zed: install dev extension` and choose this directory. Building it
needs `rustup target add wasm32-wasip2`.

## Finding the server

The extension takes the first of these that exists:

1. `lsp.vlie.binary.path` in Zed's settings. Zed runs that binary
   itself, with only the `lsp.vlie.binary.arguments` you give it, so set
   `"arguments": ["lsp"]` with the path: without it Zed runs a bare
   `vlie`, which prints its version and exits.
2. The server of the GitHub release tagged `v<version>`, with
   `<version>` the extension's own, downloaded for the host's platform
   (never the latest release). Remote hosts get the archive for the
   remote platform.
3. `vlie` on `PATH`.

Zed downloads only when you grant the `download_file` capability, in
`granted_extension_capabilities`. Without it, the extension skips the
download and uses `PATH`. Linux hosts get the statically linked `musl`
build. The download is not checked against its `.sha256` file, because
Zed unpacks the archive without handing it to the extension. A `vlie` on
`PATH` can be any version, and the extension does not warn when it
differs from its own.

## Settings

```json
{
  "lsp": {
    "vlie": {
      "binary": { "path": "/opt/vlie/bin/vlie", "arguments": ["lsp"] },
      "settings": {
        "vlie": {
          "sync": "automatic",
          "inlayHints": { "types": false }
        }
      },
      "initialization_options": { "trusted": true }
    }
  }
}
```

`settings` is the server's `vlie` section, which it reads through
`workspace/configuration` (`vlie lsp --settings-schema` lists the keys).
`initialization_options` goes to the server in `initialize`, where it
takes `telemetry` and `trusted`.

## Semantic highlighting

Zed requests no semantic tokens until you turn them on. `"combined"`
lays them over Tree-sitter's highlighting:

```json
{ "semantic_tokens": "combined" }
```

`languages/java/semantic_token_rules.json` and its Kotlin copy style
what Vlie adds to the LSP legend: `label`, and the modifiers
`smartCast`, `mutable`, `extension`, `nullable` and `platformType`.
Override them with `global_lsp_settings.semantic_token_rules`.

## Format on save

The server formats through `textDocument/formatting`. Zed formats on
save through the language server with this configuration:

```json
{
  "languages": {
    "Java": { "format_on_save": "on", "formatter": "language_server" },
    "Kotlin": { "format_on_save": "on", "formatter": "language_server" }
  }
}
```

`format_on_save` is the switch to use in Zed. The server's
`vlie.formatOnSave` (default `false`, set under
`lsp.vlie.settings.vlie`) gates `textDocument/willSaveWaitUntil`, which
Zed does not request, so it has no effect in Zed.

## Sync

The extension contributes the task **Vlie: sync project** to Java and
Kotlin files. Run it with `task: spawn`. It runs `vlie sync` in the
worktree root and shows the output in the terminal panel.

A Zed task cannot read the binary the extension resolved, so the task
runs `vlie` from `PATH`. That binary must be on `PATH` for the task,
whether it is the one you set in `lsp.vlie.binary.path` or one the
extension downloaded (which lives in the extension's own work directory,
not on `PATH`): install `vlie` on `PATH` or add its directory.

The running server does not reload a model that a task wrote, so run
`editor: restart language server` after the task finishes.

## Trust

`vlie sync` runs the project's build tool, so it refuses an untrusted
folder and exits with an error. The task reads the user's trust list,
not `initialization_options.trusted` (which affects only the language
server), so trust the folder once with `vlie sync --trust` in a
terminal, which trusts and syncs in one step. Workspace-supplied
extensions also require trust. Use `vlie trust --grant` for a trust
grant without a build, including projects without build tools.
`vlie trust` lists trust and `vlie trust --revoke` revokes it.

## Library documents

Zed does not declare `workspace.textDocumentContent` and opens only URIs
that convert to a file path, so Zed receives read-only `file:` copies
under `<cache>/vlie/library`, never `vlie-lib:` URIs. Go-to-definition
into a JDK or Maven class opens one of those copies.

## Checks

`mise run //zed:ci` runs the formatting, lint and unit tests, the check
that the grammar pins and the version match
`grammars/tree-sitter/pins.toml` and the server's version, and the
WebAssembly build.
