# Changelog

All notable changes to the Vlie extension are listed here.

## Unreleased

## 0.0.3

- In a trusted workspace, the extension starts a `vlie` that the project
  pins with mise or aqua, or one installed on your system, before the
  bundled one. To keep the bundled one, set the new setting
  `vlie.server.source` to `"bundled"`; `"system"` never uses it.
- A `vlie` from 0.0.2 or earlier is skipped with a warning, also when
  `vlie.server.path` names it. Update it, with the `vlied` beside it.
- In a workspace you don't trust, the extension no longer searches
  `PATH`.
- Added `vlie.daemon.address`, to use a daemon in a container or on the
  host. If the workspace has another path there, set `VLIE_PATH_MAP` in
  `vlie.server.env`.
- **Vlie: Show Version** and the language status show the version of the
  running server, where it came from and its daemon.
- When the daemon crashes or stops, the session reconnects and keeps
  your unsaved text.
- `vlie check` sees your unsaved edits when it shares the daemon's
  analysis with the editor, as when both use a daemon at an address.
  Pass `--disk` to check the saved files.
- A window can't open folders together that separate editors already
  have open through the daemon. Close one of those editors, or open each
  folder in its own window.
- Edits no longer wait while the server updates its usage index.
- Semantic highlighting adds the modifiers `extension`, `nullable` and
  `platformType`, and marks Kotlin operators and reassigned variables.
  All Vlie modifiers have fallback theme scopes, so a theme may now
  underline `mutable` names.

## 0.0.2

- The package bundles both server programs, `vlie` and `vlied`. If you
  set `vlie.server.path` or use `vlie` from `PATH`, keep the matching
  `vlied` beside it.
- Extensions in a workspace's `.vlie/extensions/` run only after you
  trust the workspace.
- Opening a Maven or Gradle folder that was never synced offers a sync,
  or runs it when the folder is trusted and `vlie.sync` is
  `"automatic"`.
- A failed sync shows **Vlie: Sync failed** with the affected folders,
  and offers **Show Log** and **Retry**.
- Added inlay hints for Kotlin lambdas, with the settings
  `vlie.inlayHints.lambdaReceivers` and `vlie.inlayHints.lambdaReturns`.
- Added `vlie.captureBuildDiagnostics`, which you can turn off to sync
  without the build's compiler messages.
- Added the command **Vlie: Show Version**.
- **Vlie: Restart Server** works after a server that failed or didn't
  stop in time.
- The log shows each server warning once, at its own severity.
- Added a PNG icon and this changelog to the package.

## 0.0.1

- Initial release: Java and Kotlin language support from the Vlie
  language server, with no JVM.
