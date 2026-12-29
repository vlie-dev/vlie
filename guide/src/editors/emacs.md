# Emacs

The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/emacs/README.md)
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

## Point the client at `vlie`

The client runs the `vlie` on `exec-path`. Load it from your init file.
This adds the lines to the end of `~/.config/emacs/init.el`; if Emacs
reads another init file, add them there:

```console verified needs=emacs
$ mkdir -p ~/.config/emacs
$ printf '%s\n' '' \
    '(add-to-list (quote load-path) (expand-file-name "editors/emacs" (getenv "VLIE_SOURCE")))' \
    '(require (quote vlie))' >> ~/.config/emacs/init.el
...
```

In your own init file, write the path of your checkout.

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Open a Java or Kotlin buffer and run `M-x eglot` or `M-x lsp`. This
command loads the init file, connects Eglot from a shell, and shuts the
server down before Emacs exits. The shutdown request allows 60 seconds
for indexing and persistence to finish:

```console verified needs=emacs
$ emacs --batch -l ~/.config/emacs/init.el src/main/java/example/App.java \
    --eval "(progn (require 'eglot) (setq eglot-sync-connect 60 eglot-connect-timeout 60) (apply #'eglot (eglot--guess-contact)) (let ((server (eglot-current-server))) (unless server (error \"vlie did not attach\")) (eglot-shutdown server nil 60) (message \"vlie attached\")))"
...
vlie attached
...
```

## Settings

The client has no options of its own beyond the faces `vlie-label-face`,
`vlie-smart-cast-face`, `vlie-mutable-face`, `vlie-extension-face`,
`vlie-nullable-face` and `vlie-platform-type-face`. Configure the server
through Eglot or lsp-mode.

## Troubleshooting

- **Logs:** `M-x eglot-events-buffer` or `M-x lsp-workspace-show-log`.
- **Restart:** `M-x vlie-restart`.
- **Sync:** `M-x vlie-sync`; failures appear in `*vlie-sync*`.
