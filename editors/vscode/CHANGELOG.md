# Changelog

All notable changes to the Vlie extension are listed here.

## Unreleased

## 0.0.5

- Far fewer false errors in Kotlin, and fewer in Java. Kotlin projects
  can still get some.
- Java 26 and 27 and Kotlin 2.5 are supported. Kotlin versions before
  2.0 are analyzed by the rules of 2.0.
- When you open a Bazel project, the extension offers to sync it, with
  its Java, Kotlin and Android targets.
- Projects synced by 0.0.4 need a new sync.
- A sync now passes only system, proxy and build tool variables to the
  build. Name others, such as a repository password, in `environment`
  under `[sync]` in `.vlie.toml`.
- Added `vlie.syncLoginShell`, to give a sync the variables of your
  login shell, and `vlie.syncEnvironmentFile`, to read them from a file.
  They help when you start VS Code from the desktop. The login shell
  isn't available on Windows.
- After an incomplete sync, names that Vlie can't find because of
  missing dependencies are no longer reported as errors. Code that
  native or web targets share in Kotlin Multiplatform projects can still
  get them.
- The editor follows the new `baseline`, `exclude`, groups and overrides
  under `[lint]` in `.vlie.toml`.
- A Kotlin file with a syntax error still gets the other diagnostics,
  and completion works after `?.`.
- On Windows, a new Java or Kotlin file is filled in, and renaming or
  moving one updates its class name and package.
- When the extension uses a `vlie` installed on your system, it tells
  you once about each new release. To turn this off, set
  `release_check = false` in Vlie's user `config.toml`.
- Update the extension together with an installed `vlie`: version 0.0.4
  of the extension refuses a 0.0.5 `vlie` and starts the bundled one.

## 0.0.4

- **Extract to local variable** works on a selected expression in Java
  and Kotlin, and can replace all its occurrences.
- **Change signature** changes the name, return type, access, parameters
  and `throws` of a Java method or constructor, with its overrides and
  its callers in Java and Kotlin. It asks for each value.
- **Remove unused parameter**, and moving a parameter left or right,
  also update the callers in Java and Kotlin.
- Renaming a Java field also renames its simple getters and setters. To
  turn this off, set `rename_accessors = false` under
  `[refactor.rename]` in `.vlie.toml`.
- Rename no longer changes matching words in documentation and strings.
  To change them too, set `rename_in_strings_and_comments = true` in the
  same table.
- Rename follows Kotlin named arguments, import aliases and names in
  backticks.
- Organize imports in Java adds missing imports that have only one
  candidate. New actions expand an on-demand import and qualify the uses
  of a static import.
- The import fix in Kotlin offers top-level functions, properties and
  extensions.
- Type hierarchy and go to implementation include local classes.
- CodeActionMode that need a newer language level than the project's are no
  longer offered.
- Creating a file no longer starts an endless loop of requests.
- Find usages and code lenses are much faster in large projects.
- On Windows, the modules and dependencies of Maven projects are found.
- In Maven projects, source directories that `build-helper-maven-plugin`
  adds, such as `src/main/kotlin`, no longer count as generated code, so
  refactorings work there. Sync the project again.
- `vlie.daemon.address` now overrides `VLIE_DAEMON_ADDRESS` too.
- Update the extension together with an installed `vlie`: version 0.0.3
  of the extension refuses a 0.0.4 `vlie` and starts the bundled one.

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
