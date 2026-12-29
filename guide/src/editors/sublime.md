# Sublime Text

The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/sublime/README.md)
has its details.

## Install

Install `vlie` and `vlied` as
[Getting started](../getting-started.md#install) describes, and check
that your editor finds them:

```console verified
$ vlie version
vlie ...
```

Install the LSP package with Package Control.

Check out the tag of your release, and set `VLIE_SOURCE` to the
checkout:

```sh
git clone --depth 1 --branch v<version> https://github.com/vlie-dev/vlie
export VLIE_SOURCE="$PWD/vlie"
```

Copy the package into Sublime Text's `Packages` directory, here the one
on Linux. **Preferences > Browse Packages** opens it on every system.

```console verified
$ mkdir -p ~/.config/sublime-text/Packages
$ cp -R "$VLIE_SOURCE/editors/sublime" ~/.config/sublime-text/Packages/LSP-vlie
...
```

## Point the package at `vlie`

The package runs the `vlie` on `PATH`. To use another, set `command` in
`Packages/User/LSP-vlie.sublime-settings`.

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Then restart Sublime Text, open the folder and open a Java or Kotlin
file.

## Settings

`LSP-vlie.sublime-settings` holds `command`, `selector`, `enabled`,
`experimental_capabilities` and `semantic_tokens`.

## Troubleshooting

- **Logs:** run `LSP: Toggle Log Panel` from the command palette.
- **Restart:** run `Vlie: Restart Language Server`.
