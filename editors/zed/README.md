# Vlie for Zed

The extension starts `vlie lsp` for Java (`.java`) and Kotlin (`.kt`, `.kts`)
files. It is a dev extension for now: run `zed: install dev extension` and
choose this directory. Building it needs `rustup target add wasm32-wasip2`.

## Finding the server

The extension takes the first of these that exists:

1. `lsp.vlie.binary.path` in Zed's settings. Zed runs that binary itself, with
   only the `lsp.vlie.binary.arguments` you give it, so set `"arguments": ["lsp"]`
   with the path: without it Zed runs a bare `vlie`, which prints its version and
   exits.
2. The server of the GitHub release tagged `v<version>`, with `<version>` the
   extension's own, downloaded for the host's platform (never the latest
   release). Remote hosts get the archive for the remote platform.
3. `vlie` on `PATH`.

Zed downloads only when you grant the `download_file` capability, in
`granted_extension_capabilities`. Without it, the extension skips the
download and uses `PATH`. Linux hosts get the statically linked `musl` build.
The download is not checked against its `.sha256` file, because Zed unpacks the
archive without handing it to the extension. A `vlie` on `PATH` can be any
version, and the extension does not warn when it differs from its own.

## Settings

```json
{
  "lsp": {
    "vlie": {
      "binary": { "path": "/opt/vlie/bin/vlie", "arguments": ["lsp"] },
      "settings": {
        "vlie": { "sync": "automatic", "inlayHints": { "types": false } }
      },
      "initialization_options": { "trusted": true }
    }
  }
}
```

`settings` is the server's `vlie` section, which it reads through
`workspace/configuration` (`vlie lsp --settings-schema` lists the keys).
`initialization_options` goes to the server in `initialize`, where it takes
`telemetry` and `trusted`.

## Format on save

The server formats through `textDocument/formatting` and, when `vlie.formatOnSave`
is `true`, through `textDocument/willSaveWaitUntil`. Zed formats on save through
the language server with this configuration:

```json
{
  "languages": {
    "Java": { "format_on_save": "on", "formatter": "language_server" },
    "Kotlin": { "format_on_save": "on", "formatter": "language_server" }
  }
}
```

`vlie.formatOnSave` (default `false`) is the server's own switch, set under
`lsp.vlie.settings.vlie`. Zed's `format_on_save` already requests formatting
on save, so the two are independent.

## Sync

The extension contributes the task **Vlie: sync project** to Java and Kotlin
files. Run it with `task: spawn`. It runs `vlie sync` in the worktree root and
shows the output in the terminal panel. Zed tasks cannot read the extension's
resolved binary, so the task runs `vlie` from `PATH`: when you set
`lsp.vlie.binary.path`, put that binary's directory on `PATH` too.

## Trust

`vlie sync` runs the project's build tool, so it refuses an untrusted folder
and exits with an error. Trust a folder once with `vlie sync --trust` in a terminal, which trusts and
syncs in one step, or set `"initialization_options": { "trusted": true }` for
the language server (`vlie trust` lists and revokes trust).

## Library documents

Go-to-definition into a JDK or Maven class opens a read-only document. A client
that declares `workspace.textDocumentContent` receives `vlie-lib:` URIs; any
other client receives read-only `file:` copies under `<cache>/vlie/library`.
Zed does not document that capability, so the extension relies on neither
path: the server picks the one the client declares.

## Checks

`mise run //zed:ci` runs the formatting, lint and unit tests, the check that
the grammar pins and the version match `grammars/tree-sitter/pins.toml` and
the server's version, and the WebAssembly build.
