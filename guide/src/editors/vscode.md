# Visual Studio Code

The
[plugin's README](https://github.com/vlie-dev/vlie/blob/main/editors/vscode/README.md)
has its details.

## Install

Download `vlie-<version>-<platform>.vsix` for your platform from
[GitHub Releases](https://github.com/vlie-dev/vlie/releases) and install
it. The extension isn't in the Visual Studio Marketplace or Open VSX
yet.

```sh
code --install-extension vlie-<version>-<platform>.vsix
```

## Point the extension at `vlie`

The VSIX holds `vlie` and `vlied`, so there is nothing to set up. To use
another installation, set `vlie.server.path` to its `vlie`, with `vlied`
beside it.

## Open a project

In the root of a Maven or Gradle project, sync it once. The sync runs
the project's build, so `--trust` is for a project whose build you would
run yourself.

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

Then open the folder in VS Code and trust it. The extension asks to sync
a project that has no synced model, so you can also skip the command.

## Settings

| Setting                                                                          | Controls                                 |
| -------------------------------------------------------------------------------- | ---------------------------------------- |
| `vlie.server.path`, `.source`, `.env`                                            | Which server starts, and its environment |
| `vlie.daemon.address`                                                            | A remote daemon                          |
| `vlie.java.enabled`, `vlie.kotlin.enabled`                                       | The languages served                     |
| `vlie.sync`                                                                      | Whether to ask before a sync             |
| `vlie.formatOnSave`                                                              | Formatting on save                       |
| `vlie.inlayHints.types`, `.parameterNames`, `.lambdaReceivers`, `.lambdaReturns` | Inlay hints                              |
| `vlie.captureBuildDiagnostics`                                                   | Capturing javac diagnostics on a sync    |
| `vlie.telemetry`                                                                 | Telemetry events                         |
| `vlie.trace.server`                                                              | Tracing the protocol                     |

## Troubleshooting

- **Logs:** run **Vlie: Show Output** from the command palette.
- **Restart:** run **Vlie: Restart Server**.
- **Which server runs:** run **Vlie: Show Version**.
