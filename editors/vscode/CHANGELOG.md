# Changelog

All notable changes to the Vlie extension are listed here.

## Unreleased

- Semantic highlighting declares the modifiers `smartCast`, `mutable`,
  `extension`, `nullable` and `platformType`, with theme fallbacks.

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
