# Vlie for Visual Studio Code

The user guide's [setup page](https://vlie.dev/editors/vscode) walks
through installing it and opening a project.

The Visual Studio Code extension for
[Vlie](https://github.com/vlie-dev/vlie), a language server that
formats, lints, analyzes, navigates and refactors Java® and Kotlin®
without running a JVM. The [user guide](https://vlie.dev) shows how to
[get started](https://vlie.dev/getting-started). The extension starts
`vlie lsp` and connects the editor to it. Platform packages bundle both
`vlie` and `vlied`. If you set `vlie.server.path` or use `PATH`, keep
the matching `vlied` beside the `vlie` executable.

It lives in `editors/vscode/` of the `vlie` repository, and its design
is in the repository's record:
[SPC-0882](../../project/specs/SPC-0882-extension.md) and
[SPC-0884](../../project/specs/SPC-0884-packaging-and-release.md). The
extension starts the server and shows its state. Platform packages are
attached to
[GitHub Releases](https://github.com/vlie-dev/vlie/releases); the
extension isn't in the Visual Studio Marketplace or Open VSX yet. The
Alpine packages haven't been verified in Dev Containers yet.

## Server discovery

The extension prefers a compatible system installation in trusted
workspaces, after any explicit `vlie.server.path` and mise or aqua
project pin. System discovery checks PATH and known package-manager
directories, and prefers an installation with an already-running daemon.
An untrusted workspace uses the configured user path or the bundled
pair.

Set `vlie.server.source` to `auto` (default), `system`, or `bundled`.
The bundled pair remains available as a fallback in `auto` mode. Set
`vlie.daemon.address` to use a remote daemon; a non-empty setting
overrides `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_ADDR`, while an empty
setting leaves `VLIE_DAEMON_ADDRESS`, then `VLIE_DAEMON_ADDR`, then
`[daemon] address` in `config.toml` in charge. The language status
detail and **Vlie: Show Version** display the running server's release,
source, and daemon. Compatibility follows editor protocols 2 through 13
rather than the release version.

## Semantic highlighting

Besides the standard token types and modifiers, Vlie marks `smartCast`,
`mutable`, `extension`, `nullable` and `platformType`. Each falls back
to a TextMate scope your theme styles. To choose your own colors, add
rules under `editor.semanticTokenColorCustomizations`:

```json
{
  "editor.semanticTokenColorCustomizations": {
    "rules": { "*.mutable": { "underline": true } }
  }
}
```

## Building

You need Node.js 22.18 or later, which runs the TypeScript scripts
directly. With [mise](https://mise.jdx.dev), `mise install` installs the
Node.js this repository pins, and `mise run ci` runs every check a pull
request needs. Without mise, install the dependencies and build:

```sh
npm ci
npm run build
```

The unit tests run with `npm test`. The integration tests download VS
Code 1.91.0 into `.vscode-test/` and run the extension against a stub
server:

```sh
npm run test:integration
```

To run the file-operations and daemon-hygiene end-to-end test in VS Code
1.91.0 against real `vlie` and `vlied` binaries (defaulting to
`../../target/debug/vlie`, or set `VLIE_BIN`):

```sh
npm run test:file-ops
```

The Java and Kotlin grammars and language configurations in `syntaxes/`
and `language-configuration/` are generated from the repository's
[`grammars/`](../../grammars/README.md). Don't edit them by hand;
regenerate them with `mise run assets`.

The server's settings are declared from `schema/settings.schema.json`.
To record the schema of a newer server and declare its settings again,
run:

```sh
npm run settings -- --server <path to vlie>
```

To build the platform packages from a server release, put that release's
eight archives and its `SHA256SUMS` in one directory and run:

```sh
npm run package -- --assets <directory>
```

The packages land in `out/`, one per platform with both matching
executables inside.

Licensed under the [Apache License, Version 2.0](LICENSE).

Java is a registered trademark of Oracle and/or its affiliates. Kotlin
is a registered trademark of the Kotlin Foundation. Vlie is an
independent project and is not affiliated with, sponsored by, or
endorsed by either organization.
