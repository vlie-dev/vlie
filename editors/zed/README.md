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

## Checks

`mise run //zed:ci` runs the formatting, lint and unit tests, the check that
the grammar pins and the version match `grammars/tree-sitter/pins.toml` and
the server's version, and the WebAssembly build.
