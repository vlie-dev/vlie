# Zed

The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/zed/README.md)
has its details.

## Install

The extension is a dev extension for now. Install Rust with its
`wasm32-wasip2` target, check out the tag of your release, then run
`zed: install dev extension` and choose `editors/zed`.

```sh
git clone --depth 1 --branch v<version> https://github.com/vlie-dev/vlie
rustup target add wasm32-wasip2
```

## Point the extension at `vlie`

The extension downloads the release that matches its version. To use an
installation of your own, set it in Zed's settings:

```json
{
  "lsp": {
    "vlie": {
      "binary": { "path": "/opt/vlie/bin/vlie", "arguments": ["lsp"] }
    }
  }
}
```

For that, and for the sync below, install `vlie` and `vlied` as
[Getting started](../getting-started.md#install) describes, and check
that your editor finds them:

```console verified
$ vlie version
vlie ...
```

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Then open the folder in Zed and open a Java or Kotlin file. The task
**Vlie: sync project** syncs again from the editor.

## Settings

Under `lsp.vlie`: `binary.path`, `binary.arguments` and `binary.env`;
`settings.vlie` for the server's settings, which
`vlie lsp --settings-schema` lists; and `initialization_options` with
`trusted` and `telemetry`.

## Troubleshooting

- **Logs:** run `dev: open language server logs`.
- **Restart:** run `editor: restart language server`.
