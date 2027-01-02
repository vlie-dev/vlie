# Changelog

All notable changes to Vlie will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/),
and this project adheres to [Semantic Versioning](https://semver.org/).

Before 1.0, a release (`0.0.N-pre-alpha` or minor) may break a public
surface (diagnostic codes, `.vlie.toml`, the command line, output
schemas, extension APIs, LSP custom requests) only with an entry under a
**Breaking** heading in its section.

## [Unreleased]

### Breaking

- **Editor protocol 15.** Call hierarchy resolve data identifies a
  body-local declaration by selection offset and symbol kind. Workspace
  text search resolves dependency matches through their library
  documents. Update the VS Code, coc.nvim and Neovim plugins together
  with Vlie. The plugins still support protocols 2 through 14.
- **Editor protocol 14 and code actions.** Code action resolve payloads
  use `codeAction` and carry version 3. The diagnostic JSON output names
  its actions `codeActions`; the script API uses `file.code_actions` and
  `tx.apply_code_action`. LSP kind names are unchanged.
- **Editor protocol 13.** `vlie.sync` and `vlie.openBuildFile` now
  reject malformed document arguments. Update the VS Code, coc.nvim and
  Neovim plugins together with Vlie. The plugins still support protocols
  2 through 12.

## [0.0.5-pre-alpha] - 2026-12-31

Vlie reports far fewer false errors, above all in Kotlin, because it now
infers types and resolves calls much more like the compilers do. It also
imports Bazel projects, and baselines and settings by path let you adopt
it in an existing codebase step by step.

### Breaking

- **Kotlin 2.0 is the oldest supported language version.** A project
  that declares an older one is analyzed by the rules of 2.0, without a
  promise that the result matches the compiler of that version.
  Libraries built by any Kotlin release from 1.0 are still read.
- **Retired codes.** `K27001`–`K27004`, `K27007`, `K27008`, `K27010` and
  `K27012` are gone, because no supported version can report them.
  Remove them from your configuration and suppressions.
- **Newer default language versions.** A project whose build and
  `.vlie.toml` name no version is now analyzed as Java 27 and Kotlin
  2.5, where it used to be Java 25 and Kotlin 2.4. To keep the old ones,
  set `java_version` and `kotlin_version` under `[project]` in
  `.vlie.toml`.
- **Projects need a new sync.** A project model written by 0.0.4 counts
  as out of date. In a trusted workspace the next command syncs by
  itself. In an untrusted one it stops with exit code 2, so run
  `vlie sync --trust` once, or pass `--no-sync` to use the old model.
- **A sync passes fewer environment variables to the build.** Maven,
  Gradle and Bazel now get only system, proxy, JVM, Android, Kotlin and
  build tool variables. If your build reads others, such as a repository
  password, name them in `.vlie.toml`, for example
  `environment = ["NEXUS_USER", "NEXUS_PASSWORD"]` under `[sync]`.
- **Unreadable sources stop a check.** `vlie check` now exits with 2
  when it can't read a source file or directory of the workspace. It
  used to skip it. Fix the permissions, or remove the file.
- **More Javadoc errors.** In a build that turns on `-Xdoclint`, Vlie
  now also checks references and tags in Javadoc comments, as `javac`
  does (`J28023`–`J28033`). Fix them, or change `-Xdoclint` in the
  build.
- **`--base` is only for `check`, `run` and `eval`.** `vlie rename` and
  the navigation commands, such as `vlie refs` and `vlie hover`, now
  refuse it with exit code 2. They never read the other revision, so
  leave the option out.
- **Update both sides of a daemon at an address.** A 0.0.4 `vlie` can't
  use a 0.0.5 daemon, or the other way round. If a container uses a
  daemon on the host, update both together.
- **Update editor plugins together with Vlie.** The 0.0.4 plugins for VS
  Code, coc.nvim and Neovim refuse a 0.0.5 `vlie`, because the editor
  protocol went from 9 to 12. The new plugins still work with an older
  `vlie`.

### Added

#### Languages and checks

- Java 26 and 27, and Kotlin 2.5. Vlie now covers Java 8 to 27 and
  Kotlin 2.0 to 2.5, and Kotlin checks follow the compiler version of
  the build.
- Kotlin code that ignores the nullability annotations of a Java library
  gets warnings (`K12013`–`K12017`), as from the compiler.
- Kotlin reports declarations of a package that clash across files, and
  checks overrides against classes from libraries.
- A Kotlin file with a syntax error still gets the other diagnostics.

#### Build tools

- `vlie sync` imports Java and Kotlin targets of Bazel 7 to 9, and
  Android targets as plain JVM code. After a change to a `BUILD` file or
  a macro, it reads only the affected targets again. To import a part of
  the repository, pass `--bazel-target <PATTERN>` or set `targets` under
  `[sync.bazel]`.
- A `[sync]` table in `.vlie.toml` sets the timeout, offline mode, Maven
  profiles and properties, and Gradle properties and init scripts. Each
  has an option of `vlie sync`, such as `--maven-profile` and
  `--gradle-property`. With `daemon = true` under `[sync.maven]`, a sync
  uses Maven Daemon if it is on `PATH`.
- When a download fails, the sync names the host, the cause and the
  settings file to check, and prints no credentials. `vlie doctor` shows
  which settings file and proxy apply.
- When a command syncs first, it shows the progress on stderr.

#### Adopting Vlie in a project

- A baseline hides the diagnostics you already have. Record it with
  `vlie check --all --format json --limit 0 --output baseline.jsonl`,
  then pass `--baseline baseline.jsonl`, or set `baseline` under
  `[lint]` in `.vlie.toml` to use it in the editor too. It matches the
  file, the code and the message, so moved lines don't matter.
- `[lint.groups]` sets the level of a whole group of diagnostics, such
  as `style` or `java/unused`. `vlie check --list-groups` lists the
  groups and shows which setting decides.
- `exclude` under `[lint]` turns off lints and compiler warnings for the
  paths you list. `[[lint.overrides]]` sets other levels for some paths,
  such as tests.
- Vlie obeys suppressions written for other tools, such as Error Prone,
  PMD, SonarQube, detekt and Android Lint, where it has the same check.
  `// vlie:ignore` also works at the end of a line. Compiler errors
  can't be suppressed this way.
- When a project has no `.vlie.toml`, `config.toml` in your user
  configuration directory, such as `~/.config/vlie`, supplies your own
  defaults.

#### Installation

- `.deb` and `.rpm` packages for x64 and arm64, for systems with glibc
  2.35 or later. No package repository serves them, so download each
  version from the release.
- `cargo install` builds `vlie` and `vlied` from a release tag. It needs
  Rust 1.100.1 or later.
- Vlie tells you about a new release, once for each version, on the
  terminal or in the editor. For this it asks GitHub at most once a day,
  and sends no identifier, project data or installed version. It doesn't
  ask in CI, in offline mode or when an editor uses its bundled server.
  To turn it off, set `release_check = false` in your user `config.toml`
  or `VLIE_NO_RELEASE_CHECK=1` in the environment.

#### Editors and MCP

- The editor offers to sync a Bazel project when you open it.
- In VS Code, `vlie.syncLoginShell` gives a sync the variables of your
  login shell, and `vlie.syncEnvironmentFile` those of a file. Both help
  when you start the editor from the desktop.
- `vlie mcp` works with a daemon that has mapped paths or limited
  directories. It can read and preview changes there, but not commit
  them, and it uses the saved files and the last sync.

### Changed

- When a sync couldn't get all dependencies or generated sources of a
  module, Vlie no longer reports names it can't find there. Modules with
  everything in place still get these errors, and so can code that
  native or web targets share in Kotlin Multiplatform projects.
- `compact` output keeps each diagnostic on one line, also when its
  message has several.

### Fixed

- **Kotlin calls.** Lambdas, builders, callable references, overloads
  and conversions to Java interfaces get the types the compiler gives
  them, so many false type errors and unresolved names are gone.
- **Kotlin smart casts.** They now follow safe calls and casts,
  contracts, loops, Boolean variables and comparisons.
- **Kotlin names.** Vlie finds more extensions, companion members, Java
  static members and synthetic properties, and the serializers that
  `kotlinx.serialization` generates.
- **Java inference.** Wildcards, raw types, method references and
  constructors of generic records no longer cause many of the false
  errors they did.
- **Java flow and patterns.** Vlie follows `javac` more closely on
  `switch` over sealed types and records, on pattern variables, and on
  forward references and initializers.
- **Kotlin from Java.** Java code sees the default constructors and
  `internal` members of Kotlin classes as the compiler does.
- **Maven.** A sync finds a custom local repository and tells generated
  test sources from main ones. It generates no sources again for a built
  project that hasn't changed.
- **Gradle.** A sync gets the test classpaths of Kotlin and Android
  modules right. An error in your own code no longer makes the project
  count as partly synced.
- **JDKs for Gradle.** A Gradle sync also finds JDKs in the usual system
  directories and those that SDKMAN and mise installed.
- **Windows.** VS Code fills in new files, and updates the class name
  and package when you rename or move one. `vlie mcp` no longer hangs
  when it shares the daemon, and mapped paths work.
- **Large and unusual code.** Very large projects, deeply nested code
  and long chains of `+` no longer crash Vlie, nor does a damaged index.
- **Skipped folders.** Vlie no longer leaves out a source folder because
  its name only resembles an excluded one.
- **`--config`.** `vlie fmt` and `vlie refactor` now format by the file
  you name.
- **Kotlin editing.** Completion works after `?.`, and renaming an
  `internal` member keeps its Java callers correct.

### Known issues

- Kotlin analysis still reports false errors in real projects, so don't
  fail a build on Kotlin results yet. In the last full comparison with
  the compiler, on 29 December and before the last fixes, there were
  still many, though far fewer than two days earlier.
- Java code that compiles can still get a few false errors.
- Vlie misses some errors that the compilers report. In Kotlin these
  include some values of the wrong type in returns, assignments and
  conditions, and in Java some invalid overrides and casts. Keep
  compiling your project.
- Kotlin name-based destructuring without new names can report a false
  unresolved call.
- For Java 27, some warnings still follow the rules of Java 25.
- A command whose environment variables differ from the daemon's, as in
  another terminal, runs in a process of its own. It doesn't reuse the
  warm analysis or see an editor's unsaved text. `vlie rename` and
  `vlie refactor` always run this way.
- The TCP connection to a daemon isn't encrypted, so keep it on the
  local machine or a container network. An editor session with a daemon
  at an address doesn't reconnect.
- With mapped paths or limited directories, the daemon refuses
  `vlie sync` and `vlie trust`, and the options `--base`, `--staged` and
  `--changed-since`. It doesn't load the project's own extensions, and
  checks there read the saved files.
- The Alpine x64 and ARM64 VS Code packages have not been verified in
  Dev Containers.
- On Windows, the installer can't replace `vlied.exe` while the daemon
  runs. Close your editors and run `vlie daemon stop` before you
  upgrade.
- Zed downloads the server without checking its checksum, and its sync
  task needs `vlie` on `PATH` and a language server restart afterwards.

## [0.0.4-pre-alpha] - 2026-12-27

Vlie can now change code from the command line and from scripts: it
applies fixes, renames and refactorings, and shows a diff first. A plain
`vlie check` covers only what you changed and what depends on it, and
`vlie agent setup` connects your coding agents.

### Breaking

- **A bare `vlie check` checks your changes, not the workspace.** It now
  covers the files that differ from `HEAD` and the files that depend on
  them, also with `--watch`. In a clean checkout, such as a CI job, that
  can be nothing, so pass `--all` there. When Vlie can't tell what
  changed, as in an untrusted workspace or one without Git, it checks
  everything and gives the reason on stderr.
- **The project directory of `vlie check` is an option.** Replace
  `vlie check <DIR>` with `vlie check --all --project <DIR>`. Positional
  arguments are now the files and directories to check, inside the
  project.
- **`vlie check` lists at most 50 diagnostics.** This applies to `text`,
  `compact`, `json` and `agent` output. It keeps the most severe, and a
  line on stderr says how many it left out. If a script reads the whole
  list, pass `--limit 0`. The exit code still counts every diagnostic.
- **Text output shows fixes.** Below a diagnostic, `text` output can add
  up to three lines that start with `fix:`. If a script reads the
  output, use `--format compact` or `json`.
- **SARIF fingerprints moved.** A result has
  `partialFingerprints["vlie/v1"]` in place of `resultId`. Read the new
  field if you match results between runs.
- **SARIF from `--watch` is one line for each report.** On stdout, each
  report is now a compact JSON document on a line of its own. Read the
  stream line by line. A file written with `--output` stays indented.
- **`--output` writes only regular files.** `vlie check` now refuses a
  device or a named pipe. Leave `--output` out and redirect stdout. A
  symbolic link is replaced by the report, so name its target instead.
- **More kinds of `enclosing_scope`.** In `agent` output it now also
  names records, enums, annotation types, constructors and Kotlin
  properties when they are nearest, where it used to name an outer
  scope. Accept the new values if you match on them.
- **`vlie_eval` takes `verify` as a string.** Replace `false` with
  `"none"` and `true` with `"parse_ok"`, which is now the default.
- **`vlie run` and `vlie eval` obey `--format json`.** They used to
  ignore it. They now print an object with `ok`, `result`, `tx`,
  `truncated` and `stats`, also for an error. Read `result`, or leave
  the option out to get the plain value.
- **New value types in scripts.** `type()` of a location is now
  `"Location"`. `file.declarations()`, `workspace.find()` and
  `ClassDecl.nested` now include Kotlin type aliases, which have no
  class fields, so check that `kind` isn't `"type_alias"` before you
  read those.
- **`vlie fmt --changed-since` formats committed changes only.** It
  takes the files committed since the merge base and leaves out
  uncommitted ones, so commit first or name the files. It also needs a
  trusted workspace; run `vlie trust --grant`.
- **Rename leaves documentation and strings alone.** To change matching
  words there too, and in ordinary comments, set
  `rename_in_strings_and_comments = true` under `[refactor.rename]` in
  `.vlie.toml`.
- **Renaming a Java field renames its accessors.** Simple getters and
  setters and their callers follow the field. To turn this off, set
  `rename_accessors = false` under `[refactor.rename]`.
- **Update editor plugins together with Vlie.** The 0.0.3 plugins for VS
  Code, coc.nvim and Neovim refuse a 0.0.4 `vlie`, because the editor
  protocol went from 4 to 9. The new plugins still work with a 0.0.3
  `vlie`.

### Added

#### Coding agents

- `vlie agent setup` adds Vlie's MCP server and its skills to the coding
  agents it finds. It shows a diff and asks before it writes; `--yes`
  skips the question, and `--dry-run` only shows the diff. It supports
  Claude Code, Codex CLI, Cursor, GitHub Copilot, Antigravity, Windsurf,
  Cline, OpenCode, Amp, Zed, Pi, Continue, Aider, Goose and Kiro.
- It changes your user configuration, or with `--scope project` that of
  the current directory. `--agent <NAME>` picks one agent, and
  `--mcp-only` or `--skills-only` one of the two parts. Antigravity,
  Cline and Goose have no project configuration for MCP servers, so they
  get only the skills there.
- `vlie agent detect` lists the agents it finds, and `vlie agent status`
  checks what is installed. `vlie agent update` refreshes it and keeps
  skill files you changed, unless you pass `--force`.
  `vlie agent uninstall` removes it and leaves the rest of your
  configuration.
- With `--hooks`, `vlie agent setup` also makes the agent check each
  Java or Kotlin file it edits. The agent then sees the errors in that
  file and the new ones in files that depend on it. The hook needs the
  daemon and a trusted workspace that has been synced, and gives up
  silently after two seconds. Zed, Aider and Goose don't support it.
- `vlie agent setup` and `vlie agent update` pass on the address of your
  daemon and the path of its token file, but never the token.
  `vlie agent status` checks the connection, and `vlie daemon status`
  says when an installed entry or skill is out of date.
- `VLIE_DAEMON_TOKEN_FILE` names the file with the token of a TCP
  daemon, as `--token-file` does.
- The `vlie-mcp` skill has recipes for renames and fixes that are
  checked before they are written, and for what to do when one fails.

#### Checking

- `vlie check --staged` covers staged changes and the files that depend
  on them. `--changed-since <REF>` covers the files committed since the
  merge base with a branch, without their dependents.
- `vlie check --fix` applies the safe fixes and repeats until none is
  left, for at most eight passes. It drops a pass that would add errors.
  `--dry-run` prints a diff instead and exits with 1 if there is
  something to fix. `--include` and `--exclude` limit the files.
- `vlie check --stdin --language java` or `kotlin` checks source text
  from stdin.
- `vlie check --overlay <PATH>=<FILE>` checks a file as if it had the
  text of another, together with the files that depend on it, and writes
  nothing. Repeat it for more files, and use `-` for stdin.
- `--base <REF>` runs `vlie check`, `vlie run` or `vlie eval` on the
  sources of another Git revision without checking it out. It needs a
  trusted workspace, and refuses a revision whose build configuration
  differs. `vlie_eval` takes `base` too.
- `--format github` prints annotations for GitHub Actions, and
  `--format gitlab` a GitLab code quality report. Neither is limited to
  50 diagnostics.

#### Changing code

- `vlie fix <PATH>:<LINE>:<COLUMN> --fix <ID>` applies one fix. The
  `fix:` lines of `vlie check` give the whole command, and `json` and
  `agent` output list the IDs.
- `vlie rename <TARGET> <NEW-NAME>` renames a declaration and its uses
  in Java and Kotlin.
- `vlie refactor --list <PATH>:<LINE>:<COLUMN>` lists the refactorings
  for a position or a range, and `vlie refactor <KIND> <RANGE>` runs
  one. Set its options with `--option <KEY>=<VALUE>`.
- All three print a diff and write only with `--apply`.
- These commands and `vlie check --fix` write all files or none. They
  refuse files with uncommitted changes, an untrusted workspace and one
  without Git unless you pass `--allow-dirty`. They always refuse files
  with unsaved text in an editor that the daemon serves. If a write is
  interrupted, `vlie fix --restore <RUN>` puts the old text back.

#### Exploring code

- `vlie def`, `type-def`, `impls`, `refs` and `hierarchy` answer from
  the command line what an editor's navigation does. A target is a
  position or a name such as `p.Shape#area`.
- `vlie symbols` searches declarations in the workspace, its
  dependencies or one source root. `vlie outline` lists those of a file,
  and `vlie hover` and `vlie type-at` describe one position.
- Lists stop at 50 results; `--limit 0` shows all.

#### Scripts and MCP

- Scripts can change code through `tx`: edit text, create, delete and
  rename files, rename symbols, apply fixes, format, and organize
  imports. These calls are experimental. With `--mode dry-run`,
  `vlie run` and `vlie eval` print the diff, and with `--mode commit`
  they write it. `vlie_eval` takes `dry_run` and `commit` as `mode`. A
  commit needs a trusted workspace.
- After a `tx` call, later reads in the script see the changed text, and
  `tx.check()` gives its diagnostics. Offsets and line numbers that you
  pass to `tx` still count in the text from before the script.
- With `--verify no_new_errors`, or `verify` in `vlie_eval`, a script
  that would add an error writes nothing. The JSON result lists the new
  errors and counts the fixed ones.
- `tx.change_signature` changes a Java method or constructor with its
  overrides, calls and references in Java and Kotlin. `tx.add_parameter`
  adds a parameter with a default value to a Kotlin function and updates
  its Java calls.
- A commit changes files that are open in an editor in their buffers, if
  the daemon serves the editor and it supports versioned edits. They
  stay unsaved until you save them.
- An extension can provide a transform, a script that rewrites code.
  `vlie run <NAME>` shows its diff, `--diff <FILE>` saves it, and
  `--apply` writes it. A transform that would add errors is refused. The
  built-in `replace-deprecated-call` replaces the calls of one method
  with another. `vlie_eval` runs a transform by its `name`: `dry_run`
  returns the diff and `commit` writes it.
- `workspace.diagnostics(overlays = [...])` checks proposed text without
  writing it, and each fix has an `id`.
- `vlie mcp` answers from the daemon's loaded workspace.

#### Editors

- **Extract to local variable** for Java and Kotlin, for one expression
  or all its occurrences. `[refactor.extract_local_variable]` in
  `.vlie.toml` sets whether to use `final` and `var` in Java.
- **Change signature** for Java methods and constructors: the name,
  return type, access, parameters and `throws`, together with overrides
  and with callers in Java and Kotlin. The editor asks for each value,
  which Zed and Helix can't do. On the command line, use
  `vlie refactor change-signature` with options such as
  `--option parameters="#0, int times = 1"`.
- **Remove unused parameter**, and moving a parameter left or right.
  Both update the callers in Java and Kotlin.
- Organize imports in Java also adds missing imports that have only one
  candidate, as does `vlie fmt --organize-imports`. To write on-demand
  imports from a number of names on, set `on_demand_threshold` and
  `static_on_demand_threshold` in `.vlie.toml`.
- Java can expand an on-demand import and qualify the uses of a static
  import.
- The import fix in Kotlin offers top-level functions, properties and
  extensions.

### Changed

- Rename follows Kotlin named arguments, import aliases and names in
  backticks, and accepts a new name that needs backticks.
- Type hierarchy and go to implementation include local classes.
- Editors offer only fixes that the project's language level allows.
- A key that Vlie doesn't know under `[starlark]` in `.vlie.toml` gives
  a warning.

### Fixed

- **New files in VS Code.** Creating a file no longer starts an endless
  loop of requests.
- **Find usages and code lenses.** Both are much faster in large
  projects.
- **Maven on Windows.** Vlie finds the modules and dependencies of a
  Maven project.
- **Maven source directories.** A directory that
  `build-helper-maven-plugin` adds, such as `src/main/kotlin`, no longer
  counts as generated code unless it is in the build directory.
  Refactorings and configurable diagnostics now work there. Run
  `vlie sync` again to update a project.
- **Daemon address.** The `vlie.daemon.address` setting of an editor now
  overrides `VLIE_DAEMON_ADDRESS`, not only `VLIE_DAEMON_ADDR`.
- **Two versions of Vlie.** They no longer delete each other's stored
  indexes.
- **Kotlin arrays in Java.** Java code that calls a Kotlin function
  whose inferred result is an `IntArray` no longer gets a false type
  error.
- **Reports.** `--output` replaces the file in one step, so a reader
  never sees half a report.

### Known issues

- Kotlin analysis is incomplete, and most Kotlin projects still get
  false errors, so don't fail a build on Kotlin results yet.
- `vlie check` can report errors in Java code that compiles, mostly in
  projects Vlie could only partly sync.
- A command whose environment variables differ from the daemon's, as in
  another terminal, runs in a process of its own. It doesn't reuse the
  warm analysis or see an editor's unsaved text. `vlie rename` and
  `vlie refactor` always run this way.
- The TCP connection to a daemon isn't encrypted, so keep it on the
  local machine or a container network. An editor session with a daemon
  at an address doesn't reconnect.
- With mapped paths or limited directories, the daemon refuses
  `vlie sync`, `vlie trust` and `vlie mcp`, and the options `--base`,
  `--staged` and `--changed-since`. It doesn't load the project's own
  extensions, and checks there read the saved files.
- The Alpine x64 and ARM64 VS Code packages have not been verified in
  Dev Containers.
- On Windows, VS Code may not fill in a new Java or Kotlin file, or
  update the class name and package when you rename or move one.
- On Windows, the installer can't replace `vlied.exe` while the daemon
  runs. Close your editors and run `vlie daemon stop` before you
  upgrade.
- Zed downloads the server without checking its checksum, and its sync
  task needs `vlie` on `PATH` and a language server restart afterwards.

## [0.0.3-pre-alpha] - 2026-12-26

The daemon behind your editor and the command line now limits its memory
and can serve containers, and editor sessions survive its crashes. New
Git worktrees start warm, and the Neovim plugin is rebuilt.

### Breaking

- **Checks can see unsaved text.** A `vlie check` that shares the
  daemon's analysis with an open editor covers the editor's unsaved
  buffers. The two share it when they start with the same environment
  variables, or both use a daemon at an address. Pass `--disk` to check
  the saved files. For each file with unsaved edits the output adds a
  `text_source` line, `overlay` or `disk`, which isn't a diagnostic. In
  SARIF it is in `properties.textSources` of the run.
- **`vlie_eval` reads unsaved text.** The tool of `vlie mcp` now
  analyzes the unsaved buffers of an editor that the daemon serves. Pass
  `disk: true` for the saved files. The result then ends with a block of
  `text_source` lines, one for each file with unsaved edits.
- **One analysis for each folder.** The daemon refuses to open folders
  together in one window when separate editors already have them open.
  Close one of those editors, or open each folder in its own window.
- **Editors prefer an installed Vlie.** In a trusted workspace, VS Code
  and coc-vlie now start a `vlie` pinned with mise or aqua, or installed
  on the system, before the one they bundle or download. To keep the
  bundled one, set `vlie.server.source` to `"bundled"`. They skip a
  `vlie` from 0.0.2 or earlier with a warning, also when
  `vlie.server.path` names it, so update it.
- **coc-vlie and Zed don't fall back to `PATH`.** For coc-vlie, list the
  workspace in `vlie.server.trustedRoots` in your user settings, or set
  `vlie.server.path`. For Zed, set `lsp.vlie.binary.path`, with
  `lsp.vlie.binary.arguments` set to `["lsp"]`.
- **New Neovim setup.** The plugin needs Neovim 0.11 and no longer uses
  nvim-lspconfig. Replace `require("lspconfig").vlie.setup({})` with
  `vim.lsp.enable('vlie')`, and set the absolute path of `vlie` with
  `require('vlie').setup({ server = { path = '...' } })`, because the
  plugin searches `PATH` only in trusted workspaces. `:VlieSync`,
  `:VlieRestart`, `:VlieLog` and `:VlieInfo` are now `:Vlie sync`,
  `:Vlie restart`, `:Vlie log` and `:Vlie info`. A sync needs a trusted
  workspace (`:Vlie trust`).
- **`VLIE_DAEMON_ADDR` names a daemon to use.** Any value used to run
  commands without a daemon. Now an empty or invalid address, or one
  that doesn't answer, is an error. To run without a daemon, set
  `VLIE_NO_DAEMON=1`.
- **Every command logs.** `VLIE_LOG`, or else `RUST_LOG`, now applies to
  all commands, not only the language server and the daemon. Warnings go
  to stderr by default, and `-v` adds informational messages. If you set
  `RUST_LOG` for other tools, set `VLIE_LOG=warn` for Vlie.
- **Relative `XDG_CONFIG_HOME` is ignored.** Vlie then reads its
  configuration and trust list from `~/.config/vlie`. Use an absolute
  path.

### Added

#### Daemon

- `[daemon]` in `~/.config/vlie/config.toml` also takes `enabled`,
  `max_memory_mb`, `address` and `log_level`. `VLIE_DAEMON_ENABLED`,
  `VLIE_DAEMON_IDLE_TIMEOUT_SECS`, `VLIE_DAEMON_MAX_MEMORY_MB`,
  `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_LOG_LEVEL` override the file.
  `vlie doctor` shows the settings in effect. In a project's
  `.vlie.toml` the table is ignored with a warning.
- The daemon keeps its memory within half of the machine's, or
  `max_memory_mb` (`0` for no limit). It unloads workspaces that no
  command has used for ten minutes, or sooner over the limit, and loads
  them again on the next command. On Linux and macOS it also exits when
  the system runs short of memory and no client is connected.
- `vlie daemon logs` prints the daemon's log, and `-f` follows it.
  `vlie daemon status` shows where the log is.
- `vlie daemon trace --output trace.json` records what the running
  daemon does until you press Ctrl+C, or for `--seconds <N>`. The file
  opens in Perfetto and shows how long each request waited and worked.
  It names files, workspaces and functions, but holds no source text.
- A `vlie` in a container can use a daemon on the host or in another
  container, also of another build. Start it with
  `vlie daemon start --listen <ADDR>`, and give clients the same address
  in `VLIE_DAEMON_ADDRESS` or `--daemon-addr`. Addresses start with
  `unix://`, `npipe://` or `tcp://`. TCP needs a token, from
  `VLIE_DAEMON_TOKEN` or `--token-file`.
- If the workspace has another path where the daemon runs, map it and
  your dependency caches with `--path-map <CLIENT>:<DAEMON>`, or with
  `VLIE_PATH_MAP`, which separates its entries with semicolons. Run
  `vlie sync --no-daemon` in the container first, because the daemon
  runs no build for a client with mapped paths.
- `vlie daemon start --allow-root <DIR>` serves only workspaces below a
  directory, to local commands too. `--token-root` sets the same limit
  for clients that use the TCP token, and `--allow-library-root` admits
  mapped dependency caches outside the workspace.

#### Git worktrees

- Worktrees of one repository share their stored indexes, so a new one
  starts with what another has indexed.
- In the daemon, they also share the files that are the same in both.
  Opening a worktree next to a loaded one reads only the files that
  differ. When you remove a worktree, the daemon unloads it.
  `vlie daemon list` shows which worktrees belong together, and how many
  files they share and differ in.
- A trusted worktree whose build files match a synced one gets its
  project model without running Maven or Gradle. This applies to the
  automatic sync of `vlie check`, `vlie run`, `vlie eval` and
  `vlie mcp`; `vlie sync` always runs the build.

#### Command line

- `--log-format json` writes log records on stderr as JSON lines.
- `VLIE_LOG=debug` shows how long the stages of startup take, and
  `VLIE_LOG=vlie_analysis::stage=debug` the stages of each file's
  analysis.
- `vlie version --json` adds the editor protocol, the editor features
  and the state of the daemon.

#### Editors

- Neovim: the plugin adds trust, settings, read-only library sources,
  `:checkhealth vlie` and a statusline function. It downloads its server
  if you set `server.download = true`.
- VS Code, coc-vlie and Neovim can use a daemon at an address, set in
  `vlie.daemon.address`. **Vlie: Show Version**, `:CocCommand vlie.info`
  and `:Vlie info` show which server runs, where it came from and its
  daemon.
- Highlighting marks Kotlin operators, extensions and values that are
  nullable or come from Java without nullness, and variables that are
  reassigned. The integrations for VS Code, Neovim, coc.nvim, Zed, Emacs
  and Sublime Text style these marks. All but VS Code and Neovim need
  semantic highlighting turned on first; their READMEs say how.

### Changed

- Completion, hover and go to definition keep threads of their own while
  checks and indexing run in the daemon. There, `--jobs` is the most
  threads a check may use, not a fixed number.
- `vlie mcp` goes through the daemon. `--no-daemon` turns this off.
- `vlie daemon stop` no longer ends an open editor's session. The editor
  starts a new daemon.
- Workspace indexes moved to `vlie/repos` in your user cache, so the
  first run after the upgrade indexes again.
- The daemon's log moved to `~/.local/state/vlie` on Linux,
  `~/Library/Logs/vlie` on macOS and `%LOCALAPPDATA%\vlie` on Windows.
  It keeps three files of at most 10 MiB.

### Fixed

- **Daemon crashes.** An editor session reconnects when the daemon
  crashes or stops, and keeps its unsaved text. It gives up after three
  failed attempts within a minute.
- **Typing.** Edits no longer wait while the language server updates its
  usage index, and completion does less work when many library types
  match.
- **Highlighting.** Tokens that span lines and contain characters
  outside ASCII have the right length in editors that count positions in
  UTF-16 or UTF-32.
- **Ctrl+C on Windows.** It ends a command that is waiting for input
  from a pipe, such as `vlie fmt --stdin`.

### Security

- VS Code, coc-vlie and Neovim run a `vlie` found on `PATH` or pinned by
  a project only in a trusted workspace.

### Known issues

- Kotlin analysis is incomplete. Nearly every one of the 100 or so
  public Kotlin projects Vlie is tried on still gets errors, so don't
  fail a build on Kotlin results yet.
- `vlie check` can report errors in Java code that compiles. Most come
  from projects Vlie could only partly sync, such as gRPC Java and
  logback.
- A command whose environment variables differ from the daemon's in any
  way, as in another terminal, runs in a process of its own. It answers
  correctly, but doesn't reuse the warm analysis or see an editor's
  unsaved text. `vlie_eval` does see that text.
- The TCP connection to a daemon isn't encrypted, so keep it on the
  local machine or a container network. An editor session with a daemon
  at an address doesn't reconnect.
- With mapped paths or limited directories, the daemon refuses
  `vlie sync`, `vlie trust`, `vlie mcp` and `vlie fmt --changed-since`,
  and doesn't load the project's own extensions. Checks and editors
  don't share an analysis there, so checks read the saved files.
- The Alpine x64 and ARM64 VS Code packages have not been verified in
  Dev Containers.
- On Windows, the installer can't replace `vlied.exe` while the daemon
  runs. Close your editors and run `vlie daemon stop` before you
  upgrade.
- Zed downloads the server without checking its checksum, and its sync
  task needs `vlie` on `PATH` and a language server restart afterwards.

## [0.0.2-pre-alpha] - 2026-12-25

Vlie now works as one tool: a shared background engine serves your
editor, the command line and coding agents, and an install script puts
it on your machine. Completion, navigation and checks also cover more of
Kotlin.

### Breaking

- **Two binaries.** `vlie` now runs `vlied`, the engine beside it. Keep
  both from the same build in one directory; otherwise commands report a
  broken installation and exit `2`. This also applies to a `vlie` named
  in an editor setting or found on `PATH`. To build from source, build
  both packages (`-p vlie -p vlied`) in a Git checkout, or set
  `VLIE_BUILD_COMMIT`.
- **Update the VS Code extension with the server.** The 0.0.1 extension
  doesn't recognize a `vlie` whose version has a suffix, such as
  `0.0.2-pre-alpha`.
- **Workspace extensions need trust.** Vlie skips extensions in
  `.vlie/extensions/` until you trust the workspace. Run
  `vlie trust --grant`, which starts no build, or grant trust in your
  editor. While extensions are skipped, `vlie check --format json` adds
  a line with `skipped_extensions`, which isn't a diagnostic.
- **Extension limits.** One plugin call may use 82,430 ticks (function
  calls and loop iterations) instead of 1,000,000 statements. Sources
  with expressions nested more than 500 tokens deep are refused.
- **Diagnostic codes are split.** These codes covered several problems
  and now cover one each; the others have new codes: `J08009`, `J08010`,
  `J11012`, `J13010`, `J13011`, `J13013`, `J13017`, `J13023`, `J14009`,
  `J14012`, `J14015`, `J14027`, `J15039`, `J24012`, `J31008`, `K13002`,
  `K13012`, `K14024`, `K16003`, `K16006`, `K16007`. A Kotlin class name
  used as a value without a companion object moves from `K06005` to
  `K06009`. Update tools that filter on these codes. In `[lint.rules]`,
  repeat a `J31008` setting for `J31017`, `J31018` and `J31019`, and a
  `J24012` setting for `J24015`.
- **Rules win over categories.** A code set in `[lint.rules]` now stays
  on when `[lint.categories]` turns its category off.
- **`.editorconfig` applies.** `vlie fmt` and editor formatting read
  `indent_style`, `indent_size`, `tab_width` and `max_line_length`, so
  `vlie fmt --check` can report files that passed before. Set
  `use_editorconfig = false` under `[format]` to ignore these files.
- **Stricter `vlie check`.** A project path that is missing or isn't a
  directory exits `2`, not `0`. `--watch` rejects `--fail-on`, which it
  used to ignore.

### Added

#### Install and daemon

- `install.sh` (Linux and macOS) and `install.ps1` (PowerShell 7) check
  the archive's checksum, and its build attestation when GitHub CLI can,
  then install both binaries.
- `check`, `run`, `eval`, `fmt`, `sync`, `trust` and `lsp` share a
  background daemon that starts on first use, keeps analysis warm and
  exits after ten minutes without a client. Change the time with
  `[daemon] idle_timeout_secs` in `~/.config/vlie/config.toml`. In CI,
  pass `--no-daemon` or set `VLIE_NO_DAEMON=1`.
- `vlie daemon start`, `status`, `list`, `evict`, `gc` and `stop` manage
  it.

#### Command line

- `vlie doctor` reports JDKs, build tool, trust, model freshness and
  configuration without running a build.
- `vlie init` writes a commented `.vlie.toml`.
- `vlie fmt --organize-imports` removes unused and duplicate imports and
  sorts the rest. `--stdin-filepath` formats piped text with the
  settings of that path.
- `[format]`, `[format.java]` and `[format.kotlin]` in `.vlie.toml` set
  indentation, line width and the place of static and aliased imports.
- `--color` and `NO_COLOR` control color, and
  `vlie check --dump-cst --file <PATH>` prints a syntax tree as JSON.

#### Scripts, coding agents and extensions

- `vlie run` and `vlie eval` answer questions about a workspace with
  read-only Starlark scripts. Start with `vlie eval "api()"`. The
  bundled `deprecated-callers` script lists callers of deprecated
  declarations.
- `vlie mcp`, a protocol preview that `vlie --help` doesn't list, gives
  coding agents the same scripts over MCP. `skills/README.md` has setups
  for Cursor, Zed and OpenCode, and two agent skills to copy.
- Extension API 2.0 lets plugins read and generate Kotlin declarations.
  Extensions written for API 1.5 still load.

#### Editors

- Vim: the `coc-vlie` extension for coc.nvim, built from a checkout, and
  ALE linters.
- Zed: an extension, installed from a checkout as a dev extension.
- Kotlin completion offers extensions, top-level functions and
  properties, members of lambda receivers, named arguments, and postfix
  templates such as `.let` and `.for`, adding imports as needed. Java
  and Kotlin class bodies offer override stubs.
- Kotlin inlay hints show function return types, `this` in a lambda with
  a receiver, and which lambda a result belongs to.
- Hover and signature help show Javadoc and KDoc from library sources.
- Go to implementation leads from a Kotlin `expect` declaration to its
  `actual` ones. On a call that doesn't resolve, go to definition offers
  the candidates.
- Highlighting marks Kotlin smart casts and `var` locals, and Java
  locals that are never reassigned.
- Opening a Maven or Gradle folder that was never synced offers a sync.
  A failed sync is reported with **Show Log** and **Retry**.

#### Checks

- Kotlin: unused imports, with a `quickfix` code action (`K50001`),
  integer division by zero (`K32001`), a blank `trimMargin` prefix
  (`K32003`), and syntax newer than the module's language version
  (`K27010` to `K27017`). Members of nested classes and objects are now
  analyzed. The unused-variable and redundant-type warnings run when a
  module passes `-Wextra`.
- Java: optional advice on `Optional` and collections (`J43001` to
  `J43006`) and on JDK calls that can be simpler (`J54001` to `J54006`).
  Turn on a code in `[lint.rules]`, such as `J43001 = "warning"`.
- Setup problems are reported as such: missing dependencies (`J33061`),
  a missing JDK or Kotlin standard library (`J33062`), and a project
  model older than the build files (`J33063`).

#### Build import

- `vlie trust --grant` trusts a workspace without running its build.
- `vlie sync --capture off` imports the model without capturing the
  build's compiler messages.

### Changed

- `vlie check` syncs a trusted Maven or Gradle project on its first run.
  Without a model, it suggests `vlie sync --trust` and doesn't report
  names from dependencies as unresolved. `--no-sync` skips both.
- Lints and compiler warnings are off in generated sources. Set
  `[lint] generated = true` to get them back. Errors are still reported.
- Trusting a workspace now covers every build nested inside it, except
  one with its own version control root.
- The language server's default `[analysis].memory_limit` is 1907 MiB,
  down from 4096, and the server starts freeing index memory at three
  quarters of it, also while files are open.
- Workspace indexes moved from the project's `.vlie/cache/index` to your
  user cache, one for each recent JDK and Kotlin version.
- Completion ranks nearby names before types that need an import, and
  favors what you accepted recently in the session.
- Highlighting appears as soon as a file is parsed, before the workspace
  is indexed.
- A file with 100 syntax errors, or one that takes over five seconds to
  parse, gets syntax errors only.

### Fixed

- **Stability.** A panic in one check no longer discards the other
  findings, which `vlie check` marks `[partial analysis]`, and a panic
  while handling an edit no longer ends the language server. Deeply
  nested code no longer overflows the stack. A canceled check exits `2`
  instead of passing as clean.
- **Early errors.** The language server no longer publishes false type
  errors while it is still indexing.
- **Kotlin analysis.** Overloads, constructors, operators, generic
  variance, Java properties, lambdas for functional interfaces, implicit
  `it`, inferred property types and `.kts` scripts follow the Kotlin
  compiler more closely, with fewer false errors.
- **References and rename.** Results include Kotlin operators and
  delegates, constructor calls, property overrides, Java accessors and
  annotation names, and library members used from several modules.
  Moving a Kotlin file updates references to its top-level functions and
  properties.
- **Signature help.** It works with a trailing lambda or missing
  arguments and shows actual type arguments. Library parameters show
  their name or type instead of `argN`.
- **Maven and Gradle sync.** Kotlin Multiplatform dependencies, nested
  builds, unbuilt sibling modules, filtered compiler runs, older Gradle
  releases and JDK version managers work. One unresolved dependency or
  broken generator no longer loses the rest; what is missing is listed.
- **Formatting.** Broken code in a class header stays where it is, and
  Java varargs keep the space after `...`.
- **Configuration.** `vlie check --watch` honors `--file`, `--jobs` and
  `--min-severity`. In a workspace with several folders, each folder
  uses its own diagnostic settings.

### Security

- Extensions run under stricter limits on work, nesting and output.
- The release notes say which Windows binaries are signed;
  `tools/verify-windows-release.ps1` checks a downloaded archive.
- Server archives and VS Code packages include third-party notices, and
  `SECURITY.md` says how to report a vulnerability privately.

### Known issues

- Kotlin analysis is incomplete. Nearly every one of the 100 or so
  public Kotlin projects Vlie is tried on still gets errors, so don't
  fail a build on Kotlin results yet.
- `vlie check` can report errors in Java code that compiles. Most come
  from projects Vlie could only partly sync, such as gRPC Java and
  logback.
- The Alpine x64 and ARM64 VS Code packages have not been verified in
  Dev Containers.
- On Windows, the installer can't replace `vlied.exe` while the daemon
  runs. Close your editors and run `vlie daemon stop` before you
  upgrade.
- On Windows, Ctrl+C may not end a command that reads its input from a
  pipe, such as `vlie fmt --stdin`. End it in Task Manager.
- Zed downloads the server without checking its checksum, and its sync
  task needs `vlie` on `PATH` and a language server restart afterwards.

## [0.0.1] - 2026-12-21

First public pre-alpha of Vlie, a native language server and
command-line analyzer for Java and Kotlin.

### Added

- `vlie check` reports diagnostics in text, JSON, and SARIF. Use
  `vlie fmt --check` to verify formatting in CI.
- `vlie lsp` serves diagnostics, navigation, completion, formatting,
  rename, and selected code actions over LSP for Java and Kotlin.
- `vlie sync --trust` imports modules, compiler options, classpaths, and
  generated source roots from Maven and Gradle projects, including mixed
  workspaces and Android debug variants. Analysis uses the imported
  model.
- Java analysis and formatting cover Java 8–25. The Kotlin frontend
  parses and checks language versions through 2.4. Compiler-oracle
  suites compare selected cases with `javac` and `kotlinc` as coverage
  expands.
- Starlark rules and the bundled Lombok extension support custom
  analysis.
- GitHub release assets include a server archive and a platform-specific
  VSIX for Windows, macOS, and Linux on x64 and ARM64. Linux has
  separate glibc and musl builds. Each VSIX bundles the matching server
  for its workspace host.

### Security

- Updated the VS Code test toolchain to `cross-spawn` 7.1.2 and
  `serialize-javascript` 7.1.5 while retaining the VS Code 1.91 test
  host.
