# Helix

The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/helix/README.md)
has its details.

## Install

Install `vlie` and `vlied` as
[Getting started](../getting-started.md#install) describes, and check
that your editor finds them:

```console verified
$ vlie version
vlie ...
```

Check out the tag of your release, and set `VLIE_SOURCE` to the
checkout:

```sh
git clone --depth 1 --branch v<version> https://github.com/vlie-dev/vlie
export VLIE_SOURCE="$PWD/vlie"
```

## Point Helix at `vlie`

Helix runs the `vlie` on `PATH`. This adds the language configuration to
the end of your `languages.toml`, or creates it. If yours already
configures Java or Kotlin, edit those entries instead.

```console verified needs=hx
$ mkdir -p ~/.config/helix
$ echo >> ~/.config/helix/languages.toml
$ cat "$VLIE_SOURCE/editors/helix/languages.toml" >> ~/.config/helix/languages.toml
$ hx --health java
...
...vlie: .../vlie...
...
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

Then open a Java or Kotlin file.

## Settings

Edit
[`languages.toml`](https://github.com/vlie-dev/vlie/blob/main/editors/helix/languages.toml):
`command` and `args` of the server, the project `roots`, and the Java
`formatter`.

## Troubleshooting

- **Discovery:** `hx --health java` or `hx --health kotlin`.
- **Logs:** `:log-open`, with `hx -v` for more detail.
- **Restart:** `:lsp-restart`.
