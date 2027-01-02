---
id: SPC-0160
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-7930,
    REQ-7931,
    REQ-7932,
    REQ-7912,
    REQ-7913,
    REQ-1125,
    REQ-1126,
    REQ-1127,
    REQ-1128,
    REQ-1129,
    REQ-1130,
    REQ-1131,
    REQ-1132,
    REQ-1176,
    REQ-9775,
    REQ-9504,
    REQ-9506,
    REQ-9511,
    REQ-9512,
    REQ-9518,
    REQ-9514,
    REQ-9515,
    REQ-9516,
    REQ-9519,
    REQ-9520,
    REQ-9521,
    REQ-9522,
    REQ-9523,
    REQ-9524,
    REQ-1134,
    REQ-1135,
    REQ-1138,
    REQ-1139,
    REQ-1140,
    REQ-1141,
    REQ-1142,
    REQ-8660,
    REQ-8661,
    REQ-8698,
    REQ-6951,
    REQ-8699,
    REQ-0996,
    REQ-8701,
    REQ-8702,
    REQ-8704,
    REQ-8720,
    REQ-8721,
    REQ-8722,
    REQ-9502,
    REQ-9759,
    REQ-9760,
    REQ-9761,
    REQ-9762,
    REQ-9901,
    REQ-9903,
    REQ-9985,
    REQ-9991,
    REQ-9993,
    REQ-9995,
    REQ-9796,
    REQ-7067,
    REQ-9763,
    REQ-9906,
    REQ-9907,
    REQ-6782,
    REQ-0669,
    REQ-0678,
    REQ-0756,
    REQ-0757,
    REQ-0758,
    REQ-9953,
  ]
---

# Project model and vlie sync

## Status

| Field                | Value                                                                                                                                      |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state | Partially implemented                                                                                                                      |
| Owning crates        | `vlie-project-model`, `vlie-sync-inputs`, `vlie-sync-core`, `vlie-sync-bazel`, `vlie-sync-gradle`, `vlie-sync-maven`, `vlie-sync-dispatch` |
| Related crates       | `vlie-workspace`, `vlie-salsa`, `vlie-declaration-index`, `vlie-analysis`                                                                  |

## Scope

This specification defines how Vlie discovers a project's modules,
source roots, compilations, dependencies, and compiler settings: Tier 1
convention detection (`detect_project`), per-user workspace trust gating
(`trust.rs`), Tier 2 `vlie sync` for Gradle, Maven, and Bazel,
build-file xxHash3 staleness checking with exclusive `.vlie/sync.lock`
serialization and failed-sync caching, nested-build merging, `javac`
diagnostic capture, the `.vlie/project.json` schema (version 4), and how
`vlie-workspace` projects the model into Salsa inputs. Workspace
bootstrap and VFS change handling are specified in SPC-0150 and
SPC-0140.

## Boundary

`vlie-project-model` owns configuration, project model validation,
convention detection, wrapper detection, path maps, cache identity, and
workspace trust. `vlie-sync-inputs` owns build-file discovery, hashing,
watch inputs, snapshots, and model freshness. `vlie-sync-core` owns
shared execution, publication, capture, nested-build merging, and
classpath resolution, accepting model extraction through `SyncBackend`.
The Gradle, Maven, and Bazel crates implement their respective build
models, and `vlie-sync-dispatch` routes tool selection and exposes the
combined API. `WorkspaceSource` provides authorized descriptor,
directory, and bounded file observations for convention detection,
configuration selection, and wrapper detection. `BuildDiscoverySource`
supplies the build-input collector's walk, canonical path observations,
file states, and text reads. `PathIdentitySource` derives physical path
names for trust, repository identity, configuration and session path
mapping without granting access to their contents. `RepositorySource`
supplies authorized Git metadata and bounded reads, and
`FingerprintSource` supplies repository, JDK release and configured
language identities. `TrustStore` supplies canonical trust-file reads,
exclusive update leases and atomic publication. `ModelFileStore`
supplies session identity, regular-file reads, removal and atomic model
publication. `SyncAttemptStore` supplies the execution lease, run
records, snapshots, clock, and atomic model publication. Backend
extraction and uncanceled Gradle cleanup receive `ProcessRunner`
adapters through `ProcessSyncBackend`; `FullSyncBackend` constructs the
timed adapters. All build-tool phases use the same production routing
and explicit process requests, including environment overrides and
removals. Build fingerprints and read-only inspection reuse authorized
configuration, model and build-input observations. `LauncherLookup`
supplies wrapper resolution, path lookup and execution readiness;
inspection does not change launcher permissions.

A confined daemon worker loads the client-written `.vlie/project.json`
through the session's checked path map (`SPC-0755`). The loader
translates absolute source roots before making them workspace-relative.
It translates module directories, compilation output directories, Java
toolchain homes, inline and pooled dependency archives and source
archives, path-bearing compiler options, included build paths, and
build-file fingerprints. Build-file targets inside the workspace use
workspace-relative keys with slash separators. Relative model paths
resolve against the model root (compiler path options against their
module directory). The daemon reports an unmapped or unauthorized path
as a model load error before resolving the classpath. Captured source
and generated class paths use the same policy. The worker opens the
model, the capture record, configuration files and build descriptors
through authorized workspace handles (SPC-0140), which refuse a symbolic
link in any component. The type and the authority are decided on the
opened file, so a link or a FIFO that replaces a file after its lookup
is refused. Configuration lookup stops at the workspace root. Convention
discovery looks for descriptors, modules and source roots through the
same handles and skips links. Confined attachments deny build sync and
treat repository extensions as untrusted. Git discovery and JDK
release-file reads used for cache identity also use regular-file
handles. The workspace-only model and capture paths are checked during
translation; a later open authorizes its own handle.

### Resolution tiers

| Tier                         | Source                                   | Startup cost | Accuracy                                                               |
| ---------------------------- | ---------------------------------------- | ------------ | ---------------------------------------------------------------------- |
| Tier 1: Convention detection | Filesystem layout (`src/main/java`, ...) | Under 50 ms  | Source roots and heuristic language versions only                      |
| Tier 2: `vlie sync`          | Gradle, Maven, or Bazel invocation       | Varies (JVM) | Full modules, compilations, dependencies, toolchains, compiler options |
| Tier 3: Manual               | User-authored `.vlie/project.json`       | Under 10 ms  | Complete explicit control                                              |

Vlie combines zero-JVM convention detection with explicit `vlie sync`
asking Gradle and Maven for their resolved model rather than statically
evaluating build scripts, scanning local caches, reading editor-specific
metadata, or invoking the build on every change: Gradle scripts are
Turing-complete, Maven profiles, plugins, and POM inheritance are
brittle to simulate statically, local cache scans produce false
positives, and running builds on every edit breaks progressive
availability (REQ-1125, REQ-1483).

The language server passes a cancellation flag to Gradle and Maven sync.
The process runner checks the flag before spawning and while polling the
child, drains both output pipes concurrently, and kills and reaps a
canceled child (`REQ-9826`). Sync checks the flag before preparing the
capture plugin, between build phases, between nested builds, while it
waits for `.vlie/sync.lock`, and before publication. Cancellation at any
of those checkpoints returns `SyncError::Cancelled`. The root model
stays in memory until all extraction and nested build work finishes, so
an observed cancellation preserves the root project's existing
`.vlie/project.json` and `.vlie/captured.json`. A check that is canceled
while it waits for the lock reports a failed sync and no stale file.

### Command-line interface

```text
vlie sync [--project-dir <dir>] [--build-system gradle|maven|bazel] [--offline|--online] [--timeout-secs <N>] [--maven-profile <NAME>] [--maven-property <NAME=VALUE>] [--gradle-property <NAME=VALUE>] [--gradle-init-script <PATH>] [--bazel-target <PATTERN>] [--verbose] [--build] [--resync] [--trust]
vlie trust [--grant [<dir>] | --revoke [<dir>]]
vlie check [--no-sync] [--project <dir>] [PATHS...]
```

Vlie never statically evaluates Gradle, Maven, or Bazel build scripts
(REQ-1125, REQ-9519) and never runs a workspace's build scripts until
the user trusts that workspace (REQ-0756). Untrusted workspaces never
run automatic builds (REQ-1126). In a trusted workspace with a synced
`.vlie/project.json`, `vlie check` compares its build files before
answering (xxHash3 hashes and the model feature level) and runs a locked
sync automatically when the model is stale unless `--no-sync` is passed
(REQ-0678); a trusted Maven, Gradle, or Bazel project with a build
descriptor and no model uses the same automatic sync path unless
`--no-sync` is passed. Unchanged models, and every model under
`--no-sync`, load directly from `.vlie/project.json` without invoking
the build tool (REQ-8722). In `vlie lsp`, sync defaults to
`SyncMode::Ask`, supports opt-in automatic sync via
`vlie.sync = "automatic"` for trusted folders (REQ-9824), and refuses
sync without prompting after a build-file change in untrusted folders. A
never-synced Maven, Gradle, or Bazel folder is offered its first sync
when the session starts or the folder is added (REQ-9953, `SPC-0264`).
Half-succeeded sync runs are not cached as complete models.
`vlie agent hook` requires both workspace trust and an existing valid
model, and always skips automatic sync (`SPC-0750`).

`SyncOptions` (`crates/workspace/vlie-sync-core/src/options.rs`) carries
the flags. `--resync` (`SyncOptions::resync`) syncs from scratch: it
reuses nothing an earlier sync left (REQ-8698). After verifying
workspace trust and taking the sync lock, `sync` removes the existing
`.vlie/project.json` (`discard_project_config`), keeping only its
`working_set` in memory and writing it into the new model, so a resync
that fails writes no model and leaves none behind; a model that breaks a
rule still gives its working set, and one that doesn't parse is removed
with a warning that its working set is lost. Nested builds are extracted
in memory without modifying their own published models. `sync_gradle`,
`sync_maven`, and `sync_bazel`, called on their own, use the same locked
path. A resync also discards an interrupted run's
`.vlie/sync-output.json` and runs the Gradle model again, takes no model
template (below), and it runs Maven's source generation and the captured
compile of every annotation-processor module even when the compile
records say the project is built. Each build-tool run has a timeout,
defaulting to 60 minutes (`DEFAULT_BUILD_TIMEOUT`). The `[sync]` table
in `.vlie.toml` sets `timeout_secs`, `offline`, Maven Daemon preference,
Maven profiles and properties, and Gradle properties and init scripts
for explicit and automatic syncs (including the language server). Flags
override the settings for one run. Repeatable profile and init script
flags replace their configured lists, and property flags override
individual keys. Every Maven invocation receives `-P` and `-D` arguments
and every Gradle build invocation receives `-P` and `--init-script`
arguments for the corresponding configured entries. Effective settings
distinguish interrupted or concurrent sync requests and model templates.

A model is complete when `failed_builds` is empty
(`ProjectConfig::is_complete`). A sync that kept a model from a build
that failed partway records that build in `failed_builds`, so it is
never cached or reported as complete (REQ-8698): `vlie sync` writes it
and exits `0` but prints
`Synced N module(s) to .vlie/project.json with failures:`, each failed
build's path and error lines, and a closing line saying the model may be
incomplete and to fix the failures and re-run `vlie sync --resync`, in
place of `Success!`, and `vlie lsp` logs a warning naming the failed
builds. Sync progress and warning reports go to the caller's progress
sink. Library log events follow the common filter (`warn` by default,
with `--verbose` raising the default to at least `info`). The workspace
load returns the same entries in `BootstrapReport::model_warning` when
it reads an incomplete model. `vlie check` prints them on standard error
even under `--quiet`, `vlie bench workspace` and `vlie fmt` report them,
and the language server emits them through its subscriber once
(REQ-8661). The language server also logs every line of each entry after
its own sync.

### Sync environment (`vlie-sync-core/src/environment.rs`)

A sync sees the environment of the client that asked for it, held in
`SyncEnvironment`: its own lookups of `PATH`, `JAVA_HOME`, `HOME`, and
the build tools' homes read only that environment (never falling back to
the host process environment), and every build-tool process starts from
an empty environment filled with it. The daemon gives a call the
client's environment (`SPC-0755`).

Only these variables pass, plus the names `[sync] environment` lists:

- what a process needs from the system: `PATH`, `HOME`, the user and
  shell names, `LANG`, `LANGUAGE`, `LC_*`, `TZ`, `TERM`, `XDG_*`, the
  temporary directories, `CI`, and the Windows system and profile
  variables;
- proxies and certificates: `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`, and
  `ALL_PROXY` in either case, `SSL_CERT_FILE`, `SSL_CERT_DIR`, and
  `SSH_AUTH_SOCK`;
- the JVM and the build tools: `JAVA_HOME`, `JDK_HOME`, `JAVA_OPTS`,
  `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`, `_JAVA_OPTIONS`, the Maven,
  Maven wrapper, Gradle, Android, Kotlin, and Bazel homes and options,
  and `ORG_GRADLE_PROJECT_*`;
- the version managers whose shims start them: `MISE_*`, `ASDF_*`,
  `SDKMAN_*`, and `JENV_*`.

Windows compares names without case, so there a later value of a name
replaces an earlier one however either spells it, in the overlays, the
filter, and the digest alike.

`SyncOptions::import_environment` adds to the environment before the
filter applies. With `login_shell`, it runs `$SHELL -l` (`/bin/sh`
without `SHELL`) in a process group of its own and takes the variables
it lists. It waits at most 20 seconds for the whole listing, not for the
end of the output, and then kills the group, so that a process the
profile left running holds nothing up. Windows has no login shell and
reports an error. With `file`, it reads `NAME=value` lines, each with an
optional `export` and a value optionally in quotes, skipping blank and
`#` lines and expanding nothing. A relative path starts at the workspace
root and `~/` at the home directory. The file's values win over the
shell's, and both over the client's. An unreadable file, a line that
assigns nothing, and a shell that fails, hangs, or whose output can't be
read are `SyncError::Environment`, which quotes no content.

### Downloads and credentials

The `download`, `network`, and `redact` modules of `vlie-sync-core` own
download classification and credential handling. `DownloadFailure` in
`vlie-project-model` holds and renders the failure record.

Maven and Gradle read proxies, mirrors, credentials, and trust stores
from their own settings files and JVM options, not from the proxy
variables. Vlie keeps no credential of its own.

**Effective settings.** One selection serves failure messages,
`vlie doctor`, the credentials to hide, and Maven's local repository.
Settings and credential discovery read regular files through
`BuildDiscoverySource`, reject non-UTF-8 settings text, and never read a
pipe, device, or other special file. Java properties honor CR, LF and
CRLF line boundaries, continuations and UTF-16 surrogate pair escapes.
Maven XML reads the complete text of each selected element, including
text separated by comments. Proxy URLs distinguish the authority's user
information from `@` in its path.

- Gradle: a system property comes from the user's `gradle.properties`,
  else the project's, else the one in `GRADLE_HOME`, else from
  `GRADLE_OPTS`, `JAVA_OPTS`, or `JAVA_TOOL_OPTIONS`, each name on its
  own.
- Maven: the proxy is the first active one of the user settings file
  (`-s`, else `~/.m2/settings.xml`), else of the global one (`-gs`, else
  the Maven home's), else from the system properties of `MAVEN_ARGS`,
  `.mvn/maven.config`, `.mvn/jvm.config`, `MAVEN_OPTS`, and
  `JAVA_TOOL_OPTIONS`. Arguments keep quoted paths, and a line of
  `maven.config` may hold one path with spaces.
- Bazel: the project's `.bazelrc`, else the user's.

The settings file of a sync is the strongest of those that exists, else
the user's. A proxy failure names the file that sets the proxy, and a
certificate failure the file that sets the trust store.

**Failures.** `SyncError::Download` lists one failure for each kind and
host a tool's output reports, each with its settings file, the line that
reports it, and its own message. The kinds are a refused or unreachable
proxy, refused credentials, an untrusted certificate, a missing
artifact, an unreachable host, and an offline cache miss. A line that
names no host takes the one of the report it is nested under, never that
of another. Maven Resolver's primary and additional repository failures
on one line each keep their own host and failure kind. A sync that still
produced a model warns with the same text and keeps the failures in the
`downloads` of the build's `failed_builds` entry, which the incomplete
report lists for the command line and the language server. The Gradle
init script prints the cause chain of everything a resolution fails on
or drops, so those failures are reported too. A model recovered from an
interrupted run has the errors the script wrote and no `downloads`.

**Credentials.** The process runner replaces credentials in a tool's
output before anything reads it, progress lines pass the same filter,
and the errors the init script writes into its raw model are rewritten
on disk before the model is read or recovered. Hidden are URL user
information, assignments to names that say password, secret, token,
credential, or a named secret key (such as `api-key`, `access_key`,
`private_key`, or `signingKey`, excluding bare `key` and requiring
trailing whitespace after `:` so coordinates and structured JSON keys
stay intact), authorization and `Proxy-Authorization` headers, and,
wherever they appear, the values themselves as these hold them: the
environment, `[sync] environment`, the options variables and `.mvn`
files, the `[sync]` properties, the Maven settings files, secret
properties and URL userinfo in `gradle.properties` files, and `~/.netrc`
/ `~/_netrc` `password` and `account` entries. A value of several lines
is hidden line by line. A value shorter than four characters, or `true`
or `false`, is hidden where it stands as a word of its own.

### Workspace trust list (`trust.rs`)

Vlie maintains a per-user trust list outside every workspace so a
repository cannot trust itself (REQ-0756, REQ-0758):

- **Location**: `vlie_core::user_config_dir` resolves
  `$XDG_CONFIG_HOME/vlie` when `XDG_CONFIG_HOME` is absolute, else
  `$HOME/.config/vlie` (falling back to `%USERPROFILE%\.config\vlie` on
  Windows). Empty or relative home roots count as unset; it returns
  `None` when no absolute home directory is known so no relative
  fallback can land inside a workspace. The trust list lives at
  `<user_config_dir>/trust.toml` with `#[serde(deny_unknown_fields)]`
  entries `[[workspaces]] { root, trusted_at }` (ISO-8601 UTC
  timestamp), written atomically under `<user_config_dir>/trust.lock`
  through the shared file publication protocol (SPC-0170).
- **Self-trust defense.** Vlie ignores a trust list inside the workspace
  on lookup and rejects grants and revocations there
  (`TrustError::ConfigInsideWorkspace`). It checks both the lexical path
  and the filesystem location of the directory and file against the
  canonical workspace root. Relative paths start at the current
  directory. The filesystem resolves symbolic links before a following
  `..`. For a missing path Vlie resolves the longest existing ancestor
  and appends only missing names. If it cannot resolve the location
  safely, lookup grants no trust and mutations return an error. The list
  and lock are opened as regular files from the checked canonical
  directory without following substituted links. A confined worker
  cannot read, list, grant, or revoke user trust, and its sync gate
  refuses even explicit client trust.
- **Listing and revocation.** Listing (`list_trusted_workspaces`) reads
  the configured list without deciding trust for any root. A missing
  configuration directory or file gives an empty list. An unreadable or
  malformed file returns an error. Revocation with no known
  configuration directory fails with `TrustError::NoConfigDir`.
- **Root identity**: Lookups canonicalize the queried workspace root
  (following symbolic links), strip Windows verbatim prefixes (`\\?\`
  and `\\?\UNC\`), and compare case-folded when probing a case-flipped
  path component proves the volume is case-insensitive (default
  APFS/NTFS). Stored entries are compared verbatim without
  re-canonicalizing so a symbolic link replacing a trusted path and
  targeting an untrusted directory is untrusted. Trust applies to that
  exact canonical root only: nested clones and sibling clones require
  their own grants, and a direct sync of a nested root needs a grant of
  its own. Inheritance of trust exists only inside a sync of a trusted
  root (see the single build-execution gate).
- **Single build-execution gate**: `ensure_workspace_trusted` runs
  before Gradle, Maven, Bazel, or any wrapper or capture-plugin
  subprocess in `sync`, `sync_gradle`, `sync_maven`, `sync_bazel`,
  `ensure_model_current`, the Gradle, Maven, and Bazel `extract`
  functions that every outer and nested build runs through,
  `sync_and_merge_buildsrc`, and `maven::package_modules`.
  `package_modules` runs the outer Maven build to package modules a
  nested Gradle build reads, so it checks the outer root against the
  outer build's own options, and a grant held only by the nested build
  never starts it. Nested builds invoked during an outer sync of a
  trusted `SyncOptions::project_dir` inherit that trust, whether or not
  the outer build references them, when their canonical root lies inside
  the trusted outer canonical root without crossing into a separate
  nested VCS root (`.git`, `.hg`, `.svn`, or `.jj`); a nested build with
  a VCS root of its own, or one outside the root reached through `..`,
  requires its own trust grant. Inheritance is measured from
  `SyncOptions::project_dir` only, so a nested checkout with its own VCS
  root that holds a grant of its own, synced from the outer root, does
  not pass its trust to the builds inside it: those need their own
  grants, or a sync of that checkout directly.
  `SyncOptions::trust_policy` supports `TrustPolicy::UserList`
  (default), `TrustPolicy::ClientTrusted` (editor
  `initializationOptions.trusted: true` or corpus harness, falling back
  to `trust.toml` for separately granted nested roots), and
  `TrustPolicy::ClientUntrusted` (editor
  `initializationOptions.trusted: false`).
- **Refusal contract (REQ-0757, REQ-0669)**: Untrusted sync attempts
  fail immediately with `SyncError::Untrusted { build_tool }`, whose
  `refusal_message` states the refusal and names no remedy:
  `vlie: this workspace isn't trusted, so its <Gradle|Maven|Bazel> build won't run`.
  Each caller appends `; ` and the remedies it has:
  - `vlie sync`, `--if-stale` included:
    `run 'vlie sync --trust' to trust it`.
  - CLI commands that take `--no-sync`:
    `run 'vlie sync --trust' to trust it, or pass '--no-sync' to use the last synced model`.
  - MCP script calls:
    `run 'vlie sync --trust' to trust it, or pass the argument `no_sync` to use the last synced model`.
  - The language server, in the log of a refusal and, for trust revoked
    after a sync was accepted, in the failure log and notice:
    `trust the folder in your editor, then sync again` for a folder the
    client declares untrusted, and otherwise
    `to trust it, pass this directory to 'vlie trust --grant': <root>`.
  - A nested build that trust keeps from running, in its warning and
    `failed_builds` entry:
    `to trust it, pass this directory to 'vlie trust --grant': <dir>`.

  The CLI prints its message to stderr and exits `2`. Granting and
  revoking trust are CLI-only (`vlie sync --trust`,
  `vlie trust --grant [DIR]`, `vlie trust --revoke [DIR]`). The grant
  command records trust without starting a build. Workspace extension
  loading uses the same trust list for CLI analysis and the client trust
  policy for LSP (SPC-0330); `vlie-extension-starlark` exposes no
  trust-grant or trust-mutation host function.

### Build-file hashes, sync locking, and pre-answer staleness check

`hash_build_input` (`vlie-sync-inputs/src/input_hash.rs`) streams the
raw bytes of one build input through an 8 KiB buffer, following links,
and returns a `BuildInput`: `Regular` with its digest, `Missing` (also
where a file takes the place of a parent directory), `NotRegular` for a
directory, FIFO, socket, pipe or device, which is never read, or
`Unreadable` when the path can't be opened or read to its end. The file
is opened without blocking through the common filesystem boundary
(`regular_file.rs`, SPC-0140) and its type is checked on the open
handle, so a special file that replaces a build input after an earlier
look is refused. The inputs are named by their resolved paths. In a
confined daemon worker, a path outside the grants or one with a link in
it is `Unreadable`. `BuildInput::change_since` compares the result with
a recorded digest and returns `Unchanged`, `Created`, `Changed`,
`Deleted`, `Unreadable` or `NotRegular`. The text reads that follow
references open their files the same way, and every read of a
`.vlie.toml` does so with workspace authority.

`collect_build_file_hashes` computes deterministic 64-bit xxHash3 hex
digests (`{:016x}`). Keys use the canonical file path with `/`
separators, relative to the workspace for files inside it. Only a
`Regular` input has a digest, so a recorded file that is deleted,
unreadable or no longer a regular file is a change. An unreadable or
non-regular input names no other input. The walk follows links to
individual build files without descending into linked directories.
Explicit references resolve through the filesystem, so a parent
component after a directory link names the parent of the link target.
The inputs include

- the files that a build tool reads by their names, in one table
  `hashes/names.rs` that the hashes, `is_build_input`, `BuildInputs` and
  the language server's watchers share (`BuildInputs::name_patterns`),
  at any depth below the root:
  - Gradle: `*.gradle` and `*.gradle.kts` (settings can give a project's
    script any such name), `settings.gradle*`, `gradle.properties`,
    `gradle.lockfile`, `buildscript-gradle.lockfile`,
    `settings-gradle.lockfile`, and, in a `gradle/` directory,
    `*.versions.toml`, `dependency-locks/*.lockfile`,
    `verification-metadata.xml`, `gradle-daemon-jvm.properties` and
    `wrapper/gradle-wrapper.properties`;
  - Maven: `pom.xml` and, in a `.mvn/` directory, `maven.config`,
    `jvm.config`, `extensions.xml`, `settings.xml`,
    `maven-user.properties`, `maven-system.properties` and
    `wrapper/maven-wrapper.properties`. Other files of `.mvn/` are not
    inputs, because build extensions write there in every build;
  - Bazel: `MODULE.bazel`, `*.MODULE.bazel`, `MODULE.bazel.lock`,
    `WORKSPACE`, `WORKSPACE.bazel`, `BUILD`, `BUILD.bazel`, `*.bzl`,
    `.bazelrc`, `*.bazelrc`, `.bazelversion`, `.bazelignore` and
    `maven_install.json`;
- every file under `buildSrc/` except those in its output directories.
  Below a `src` directory of `buildSrc` no directory is an output, so a
  package named `build`, `out` or `target` is hashed;
- for every included build (`includeBuild`), the files above and, for
  each of its projects whose script applies `kotlin-dsl`,
  `java-gradle-plugin` or `groovy-gradle-plugin`, by its short or its
  full id, every file under the project's `src/main`, because the
  including build runs the plugins compiled from it;
- every transitive local script applied via `apply from:`,
  `apply(from = ...)` or `apply { from(...) }`, and the version catalogs
  that `from(files(...))` declares;
- the local parent POMs and the modules a valid project-root POM names,
  those of every profile included, also when a module names a POM file
  other than `pom.xml`. Build-input collection, nested discovery and
  inherited POM resolution share the project XML parser; non-project
  documents and documents with unresolved external entities contribute
  no reactor references;
- for a workspace that holds a `pom.xml` and has no `.mvn/` at its root,
  the files of the nearest `.mvn/` above it, which is the one Maven
  reads (the `.mvn/` of a parent POM is not), and the settings and
  toolchains files that the options in a `maven.config` name, outside
  lines that start with `#`;
- the files that a `.bazelrc` imports with `import` or `try-import`,
  transitively;
- every place configuration discovery looks up to the file it finds:
  `.vlie.toml` in the root and its ancestors, then the user's file. Each
  is watched; one that is there but unreadable makes the model stale;
- the parsed nondefault `[sync]` settings of the discovered `.vlie.toml`
  and the Gradle init scripts they name. The settings digest ignores
  unrelated tables and comments; malformed TOML, an unsupported schema
  or invalid sync settings are hashed as raw bytes. Build property
  values may be secrets: only their digest reaches a file, and neither
  the debug form of the settings, a parse error nor the build command
  that `--verbose` logs shows one. Sync loads the build settings
  independently of analysis and formatting values. The configuration
  path is watched even when it has no sync settings.

The walk skips `.git`, `.gradle`, `.vlie`, `.idea`, `.kotlin`,
`node_modules`, `bower_components`, `bazel-bin`, `bazel-out`,
`bazel-testlogs` and `bazel-genfiles`. In a build directory it also
skips subdirectories carrying their own VCS root marker
(`.git`/`.hg`/`.svn`/`.jj`) and, outside Bazel workspaces, `target`,
`out`, `build` and `src/`, whose test fixtures hold builds of their own.
In a Bazel workspace a package can have any of those names. A module
directory of the synced model and an included build are read wherever
they are. A build file that isn't there yet is an input of such a module
under the names its tool gives it by convention: in a Bazel workspace
`BUILD` and `BUILD.bazel`, else Gradle's build and settings scripts,
`gradle.properties`, a project's lockfiles and `pom.xml`. A POM or
script is read whatever its encoding, with a replacement character for
bytes that aren't UTF-8.

Vlie follows the local Maven parent chain even outside the workspace.
Each parent path is relative to the POM that declares it. An omitted
`relativePath` selects `../pom.xml`, a directory selects its `pom.xml`,
and an empty element, or one with a `${...}` expression, stops local
lookup. A parent can have any filename. Vlie visits each canonical POM
once, so a cycle terminates.

A Gradle script is read in the context of the build that owns it: the
nearest directory above it, up to the root of the tree being walked,
that holds a `settings.gradle` or `settings.gradle.kts` or is named
`buildSrc`. `$rootDir`, `project.rootDir`, `rootProject.rootDir`,
`rootProject.projectDir` and `rootProject.file(...)` in an applied path
resolve against that build's root, so an included build's
`apply(from = "$rootDir/gradle/conventions.gradle")` names the included
build's own script, whether the included build was found by the outer
walk or from the synced model after a reload. The worktree delta
(`SPC-0140`) uses the same discovery through `is_build_input`, for the
inputs known by place and name, and `referenced_build_inputs`, for those
that the scripts, POMs, Maven options and Bazel options of a tree name,
without walking a directory. The worktree comparison receives sorted,
deduplicated relative paths with parent traversals resolved through the
filesystem, retaining symlink aliases without parent traversals. The
watched inputs retain the original spellings so removing a directory
link used by a reference can invalidate the model. An applied script is
read in the context of the build that applies it, and a script two
builds apply is scanned once per build and hashed once.

`sync`, `sync_gradle`, `sync_maven`, `sync_bazel`, and
`ensure_model_current` hold an exclusive OS lock (`std::fs::File::lock`)
on `.vlie/sync.lock` from before the build tool starts until the model
is published. `sync_gradle`, `sync_maven`, and `sync_bazel` are `sync`
with the build tool fixed, and all five share one build-then-publish
path (`run_sync`):

- **Build tool selection (`selected_build_system`)**: A sync runs the
  tool `--build-system` names, else the tool the published model's
  `build_system` records while the root still holds that tool's
  descriptor or wrapper, else the tool the root's files name. A root
  that holds more than one tool's files (for example `pom.xml`, Gradle
  scripts, or `MODULE.bazel`) keeps the tool it was synced with across
  automatic syncs and plain `vlie sync` runs, until the user names
  another one.
- **Run record (`vlie-sync-core/src/run.rs`)**: Each build root a sync
  reads, the outermost and every nested one, has `.vlie/sync-run.json`,
  written atomically through the shared file publication protocol
  (SPC-0170):
  `{ run, request: { build_system, build, offline, settings_digest, model_features, environment_digest, resync, capture }, build_files, unreadable_inputs, state }`.
  The request records `model_features`, so a run of a different level
  cannot supply a concurrent result or a cached failure.
  `environment_digest` tells the sync's environment from another one, so
  that a sync takes neither the result nor the cached failure of a run
  in a different environment. It covers every variable the build tool
  gets. `capture` is `enabled` or `disabled` and defaults to `enabled`
  in a record that names none. `build_files` is the snapshot of the
  root's build-file hashes taken before the build tool starts, and
  `state` is `running`, `published`, or `failed` with the error text.
  `unreadable_inputs` is written as `true` when a build input couldn't
  be read for that snapshot. A run's cached failure or interrupted raw
  model stands for the current build files only when their digests are
  equal and every input was readable both then and now. The record is
  written before the tool starts; a sync that can't write it starts no
  build and fails with `SyncError::RunUnrecorded`.
- **In-memory build (`build_model`)**: The outer build's model, its
  `buildSrc`, and every nested build are extracted and merged in memory.
  A sync writes nothing to `.vlie/project.json` while it runs, so a
  reader that arrives mid-sync still loads the last published model with
  its recorded `build_files`, finds the hashes stale, and waits on
  `.vlie/sync.lock` instead of taking a half-built model for a legacy
  one.
- **Per-root locks**: A nested build root is a root a user can also sync
  directly, and both syncs use its `.vlie/sync-output.json`. An outer
  sync therefore takes the nested root's own `.vlie/sync.lock` after the
  nested trust check and holds it, beside the outer root's, until the
  outer model is published and the nested raw model is removed; the
  Gradle `buildSrc` extraction holds `buildSrc`'s lock while it writes
  and reads its raw model. Locks are taken from the outer root inwards
  only, and a root two outer builds both name is locked once and its
  build run once. So two syncs don't wait on each other, except two that
  start at the same time in builds that include each other, which wait
  until one is canceled. A sync that waits for a lock ends with
  `SyncError::Cancelled` once its caller cancels, and an error about the
  lock names its file.
- **Input snapshot and drift (`InFlight::inputs_held`)**: Before
  publishing, the sync reads the hashes of the build files the finished
  model names, then reads every build root's files again and compares
  them with that root's snapshot. A file the model names that no
  snapshot held (one only the new model reveals) must be strictly older
  than the start of the attempt. `BuildFiles` reads observed digests,
  canonical paths, and modification times through `BuildSnapshotSource`.
  The disk adapter supplies the build walk and metadata. An unreadable
  input in either snapshot refuses publication even when its digest map
  is equal. Files held by snapshots need no time probe; an equal
  timestamp or failed probe of an unheld file refuses publication. When
  any file changed, was added, or was deleted while the build tools ran,
  the model describes neither revision: the sync discards it with every
  raw model, and runs the build once more. The second attempt's snapshot
  of the outermost root includes every build file the discarded model
  named, so a file only the model reveals is compared by digest from
  then on, and a build that rewrites such a file without changing it
  publishes on the second attempt. A second drift fails the sync with
  `SyncError::BuildFilesChanged`, writes no model, and records no
  failure, so the next call tries again. An input the build writes
  itself, such as a lockfile, settles this way: the second run finds and
  writes the same content.
- **Single publish (`publish`)**: A sync writes `.vlie/project.json`
  exactly once through the shared atomic publication protocol
  (SPC-0170), with every nested build merged and `build_files` set to
  the hashes read before the drift check, so a file that changes after
  the check is published under the digest the build read and the next
  check finds it stale. `publish` takes the held lock guard as a
  parameter, so no path writes a synced model without the lock. After
  the write the sync deletes each Gradle build's
  `.vlie/sync-output.json` (outer and nested), sets the outermost record
  to `published`, removes each nested root's record, and collects the
  `javac` capture.
- **Failure record**: On failure, the sync sets the outermost record to
  `failed` with the error, keeping the snapshot it began with, and
  leaves the last `.vlie/project.json` untouched. An error that says
  nothing of the build files is recorded nowhere: a refusal, a
  cancellation, a root with no build, a missing build tool or JVM
  (`NoGradle`, `NoMaven`, `NoBazel`, `NoJvm`), a wrapper that can't be
  made executable (`WrapperNotExecutable`), `RunUnrecorded`,
  `FailureUnrecorded`, model publication I/O failures, and
  `BuildFilesChanged`. The record then stays `running`, so the next
  check syncs. When the record can't be written, the sync fails with
  `SyncError::FailureUnrecorded`, whose message carries both the build's
  failure and the reason the record wasn't stored.
- **Reuse while waiting (`ended_while_waiting`)**: `sync`,
  `sync_gradle`, and `sync_maven` read the run record on arrival and
  again once they hold the lock. When a run with an equal request ended
  in between, the waiting sync takes its result instead of running the
  build: the published model when its `build_files` still match the
  files on disk and contains current feature-level information, or the
  recorded failure (`SyncError::Repeated`) when the snapshot it failed
  on still matches. A sync that arrives after the last run ended waited
  for none and always runs its build, so repeating `vlie sync` refreshes
  a model whose build files didn't change. Syncs waiting in the same
  process acquire the build lock in arrival order, so a later request
  cannot overtake the waiter and replace the completed run record.
- **Freshness verdict (`vlie-sync-inputs/src/freshness.rs`,
  `REQ-1132`)**: `check_model(root, model)`, and `model_freshness` for
  the verdict alone, return `Freshness::Current`, `Stale { changed }` or
  `Unknown`, runs no build tool and takes no lock. With recorded
  `build_files`, `changed` holds a `StaleInput` for every build input
  that differs from the record, with its path and `InputChange`, judged
  by `BuildInput::change_since`: a recorded file that is now unreadable
  or not a regular file, and an unreadable file that no sync recorded,
  are changes too. A special file that no sync recorded is not. A
  recorded input that is no longer among the inputs found is read again
  to tell `Deleted`, `Unreadable` and `NotRegular` apart, and one that
  is still a regular file, because nothing refers to it any more, is
  `Changed`. A model without `build_files` or with `model_features`
  below the running sync level is stale regardless of its timestamp.
  When no build file difference is known, `changed` contains the model
  path itself, as `Changed`. `Unknown` means no usable model exists.
  `check_model` also returns the `BuildInputs` the hashes were read from
  (`vlie-sync-inputs/src/build_inputs.rs`): every file read or declared,
  found or not, under each path that names it, the published model, and
  the build trees walked, each with whether its files are inputs by name
  or, as the sources of the build's own plugins, whatever their names
  are. The discovery also runs when freshness is `Unknown`, so unsynced
  builds have live input membership for watching and sync prompts.
  `BuildInputs::contains_file` tests exact discovered or declared paths,
  and `BuildInputs::allows_file` includes paths that can join the
  discovered trees by their name or place. Both test membership without
  filesystem access; callers can supply resolved paths or recorded
  aliases. The disk-side `BuildInputs::admits_file` accepts exactly
  discovered or declared paths and new paths reachable by the same walk
  as discovery. It tests the intervening directories with the walk's
  name, place, and nested VCS-root rules. Before discovery lands,
  `BuildInputs::admits_root_file` applies the workspace build walk's
  rules. `BuildInputs::affected_by` also includes directory events that
  can alter the verdict. `stale_anchors(root, changed)` picks where the
  diagnostic goes without reading the inputs again: those that are
  neither `Deleted` nor `NotRegular`, or, when none is left, the root's
  `pom.xml`, Gradle build or settings file, else `.vlie/project.json`.
- **Root descriptor discovery
  (`vlie-sync-inputs/src/build_inputs.rs`)**: `folder_holding` selects
  the deepest containing workspace folder by physical path, resolving
  through the longest existing ancestor and normalizing parent segments.
  The same resolution is available as `build_input_path` for build-input
  observers. `build_file_for` uses that helper for a supplied document
  or searches folders in caller order when no document is supplied. It
  finds the preferred regular-file descriptor in that folder, preserving
  the folder's path spelling for editor commands (`SPC-0268`). The same
  build discovery source supplies physical path identity and VCS-marker
  observations for watch admission and directory pruning.
- **Stale-model diagnostic (`REQ-1132`)**: `J33063 ProjectModelStale`,
  "Project model is stale. Run `vlie sync`.", is an information
  diagnostic at `0:0` of a build file or the model itself. `.vlie.toml`
  can't disable or re-level it. `vlie check` reports it once per run, on
  the first anchor, when it answers from a stale model without a
  successful sync: under `--no-sync`, when no build tool is available,
  after a failed sync and after a cached failure
  (`ModelSyncOutcome::stale_build_files`); `--min-severity warning` and
  `error` drop it, and `--watch` reports it in the initial batch.
  `vlie lsp` publishes it on every anchor of every stale workspace
  folder, under any `vlie.sync` setting and in untrusted folders, until
  the folder's model matches its build files and current feature level
  again (`SPC-0262`). Watch coverage recovery checks each folder again,
  including its inputs and build trees outside the workspace folders
  (`SPC-0266`).
- `ensure_model_current(root, options, mode)` compares with
  `model_freshness`. `SyncCheckMode::NoSync` returns `Skipped` with the
  verdict (`Unknown` without a loadable model) and does nothing else.
  Otherwise it returns `NotSynced` when there is no loadable model and
  first-sync handling does not apply, and `Current` when a loaded model
  is current. A stale model without an available build tool returns
  `Skipped` with the stale verdict. Otherwise, when the model is stale,
  it checks workspace trust first (returning `Err(SyncError::Untrusted)`
  immediately when untrusted), then acquires `.vlie/sync.lock`, compares
  the reread `.vlie/project.json` and selects the build tool again (so
  waiting concurrent callers never double-sync or invoke a missing
  tool), then reads the run record (returning `FailedSyncCached` with
  the recorded error while the build files still match the snapshot the
  failed run began with, the same tool, `build` and `offline` flags and
  effective sync settings agree, and the recorded feature level equals
  the running one), and otherwise runs a fresh sync returning `Synced`
  or `SyncFailed`. A model template (below) is looked up before the
  recorded failure and the build. `SyncFailed` and `FailedSyncCached`
  carry the build files that differ from the model read under the lock,
  the one a failure leaves in use, none for a first sync. With
  `SyncCheckMode::AutoSyncIncludingFirst` (used by `vlie check`), a
  missing model at a Maven, Gradle, or Bazel build descriptor triggers
  the same lock, model recheck, and failure reuse. A first successful
  publish returns `FirstSynced`. If the workspace is untrusted, this
  mode returns `UntrustedUnsynced` with the detected build tool before
  locking or invoking the tool. `SyncFailed` carries the sync's error
  text, including the record-write reason of a `FailureUnrecorded` or
  `RunUnrecorded` failure, so a check that can't cache a failure says
  why the build runs again.

### Model templates shared by sibling worktrees

The `fingerprint` and `template` modules of `vlie-sync-core` own these
templates.

A worktree whose build matches a synced one of the same repository gets
its model without running Maven, Gradle, or Bazel (REQ-6223).

- **Fingerprint**: BLAKE3 over the Vlie version, the build tool the sync
  would run, the JDK discovery selects (feature version and `release`
  file digest), the bytes of `.vlie.toml`, the effective sync settings
  digest, the Kotlin version (`[project].kotlin_version`, else what
  convention detection reads from the build files) and the sorted
  `(path, hash)` pairs of `collect_build_file_hashes` from a walk of the
  checkout alone, which a checkout with no model computes too.
- **Store**: After a sync publishes a complete model, it writes the
  model to
  `<cache root>/repos/<repository group id>/models/<fingerprint>.json`.
  The inputs of the fingerprint are read before the build runs, and the
  model is stored only when reading them again gives the same inputs and
  the published `build_files` hold each of their build files with the
  same hash. The cache root is the user cache directory
  (`SyncOptions::with_cache_root` replaces it), and `SPC-0150` defines
  the group id. The write uses the shared atomic publication protocol
  (SPC-0170). A model with failed builds or unresolved dependencies is
  not stored, and a template that can't be written is logged and costs
  only the reuse. The working set is left out.
- **Root independence**: The path fields of a stored model (class
  outputs, other compilers' outputs, dependency archives and their
  source archives, toolchain homes; source roots are relative in every
  model) are relative to the root, `.` for the root itself. A path
  outside the root stays absolute. In every other string, such as a
  compiler argument, each mention of the root that begins a path, alone,
  in a path list or as the value of an option, is the token
  `${vlie:root}`. Where a link makes the root the sync was given differ
  from the canonical one, that spelling is `${vlie:given-root}`, in path
  fields too.
- **Checkout dependence**: A build depends on its checkout when the
  model still names the root after this, when a path field is relative
  in the synced model, or when a class output or generated-source
  directory does not resolve inside the checkout: its path has a parent
  component, or what exists of it lies outside the root once links are
  followed. Such a sync writes `<fingerprint>.checkout-dependent` in
  place of a template. No sync removes that file. A lookup checks the
  marker before and after the regular-file template read, so a marker
  published during that read wins and each checkout of the fingerprint
  syncs on its own. `TemplateCacheSource` supplies these observations
  and atomic publication.
- **Lookup**: `ensure_model_current`, after the trust check and under
  `.vlie/sync.lock`, looks up the fingerprint of a checkout whose model
  is missing or stale, unless `SyncOptions::resync` is set. A canceled
  check publishes nothing. `sync`, `sync_gradle`, `sync_maven`, and
  `sync_bazel` always run the build.
- **Materialization**: The paths and tokens are resolved against the
  checkout's own root and the model is published as a sync publishes
  one. `.vlie/sync-run.json` is removed, so an earlier sync's failure
  isn't reported beside the reused model. A template records what the
  synced checkout had on disk: source roots, toolchain homes and the
  class directories of compilers Vlie doesn't analyze as directories
  that hold a file, and dependency archives as files (or as such a
  directory, for a class directory on the classpath). The class
  directories of javac and kotlinc are not recorded. Materialization is
  refused, and the check syncs, when a recorded path is absent or of
  another kind here, when the `src/<set>/<language>` directories of the
  root and modules differ, when the build-file hashes collected with the
  model (module directories, included builds, parent POMs) differ from
  the recorded ones, when the model lacks current feature-level data,
  when an output or generated-source directory does not resolve inside
  this checkout, or when the model is invalid.
- **Captured diagnostics**: Before it publishes a reused model, Vlie
  removes the `.vlie/captured.json` of an earlier sync, because it
  doesn't describe that model. A record that says capture is off stays.
  When the record can't be removed, the check syncs.

`vlie doctor` uses the same freshness verdict as `ensure_model_current`.
It reads the published model and last sync run record without locking or
syncing. It reports whether a loaded model is current or stale, or
whether the model is missing or invalid, and reports the last recorded
failure alongside the published model's failed builds.

Doctor inspects the initial build launcher JVM from `JAVA_HOME` or the
`java` executable on `PATH`. The capture plugin uses its own JDK
discovery, including the compiler needed to build it. Doctor does not
use capture discovery to determine the launcher's JVM.

### `.vlie/project.json` schema (version 4)

The Vlie writer records its release in the optional top-level
`writer_version` string. Doctor reports an unknown writer when the field
is absent or is not a string. The integer `model_features` records the
information level provided by sync, independently of schema and writer
release. Missing levels deserialize as zero. Level 1 covers the model
fields in the feature inventory test in
`tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs`,
including compiler arguments, toolchains, generated roots, compilation
outputs, and build-file hashes. A sync that starts recording a new field
increments `MODEL_FEATURES` and extends the inventory for that level.
Successful build syncs stamp the current level. Reused templates retain
their recorded level and require current freshness. A newer level or a
writer release difference alone does not make a model stale.

```json
{
  "version": 4,
  "model_features": 1,
  "writer_version": "0.0.1",
  "synced_at": "2026-06-07T12:00:00Z",
  "build_system": "gradle",
  "jar_pool": [
    {
      "id": "com.google.guava:guava:33.0.0-jre",
      "group": "com.google.guava",
      "artifact": "guava",
      "version": "33.0.0-jre",
      "path": "/home/user/.gradle/caches/.../guava.jar",
      "source_path": "/home/user/.gradle/caches/.../guava-sources.jar",
      "scope": "compile",
      "direct": true
    }
  ],
  "modules": [
    {
      "id": ":app",
      "display_name": "app",
      "path": "app",
      "source_roots": [
        {
          "path": "app/src/main/java",
          "kind": "source",
          "language": "java",
          "generated": false
        }
      ],
      "dependency_refs": [{ "ref": 0, "scope": "compile" }],
      "module_deps": [
        { "id": ":core", "scope": "compile", "exported": false }
      ],
      "compiler": {
        "java_release": 21,
        "kotlin_version": "2.0.0",
        "kotlin_language_version": "2.0"
      },
      "compilations": [
        {
          "name": "main",
          "source_roots": ["app/src/main/java"],
          "scopes": ["compile"],
          "java_output": "/home/user/repo/app/build/classes/java/main",
          "classpath": [
            { "ref": 0 },
            { "module": ":core", "compilation": "main" }
          ]
        }
      ]
    }
  ]
}
```

The schema mirrors `ProjectConfig` in
`crates/workspace/vlie-project-model/src/config.rs`. Optional fields are
omitted when absent, and `version` (`PROJECT_CONFIG_VERSION = 4`)
versions the schema (REQ-1127). Version 2 separates `--release`
(`java_release`) from `-source` (`java_source`); when loading a
version-1 file, `load_project_config` loads `java_release` as
`java_source` unless the module's `java_compiler_args` explicitly pass
`--release` with that level, so a version-1 file reads the JDK runtime
image instead of `ct.sym` until resynced (REQ-9775). Version 3 adds
Kotlin Multiplatform compilation metadata. Version 4 records each
compilation's class output directory (`-d`) in
`CompilationConfig::java_output`; older models without `java_output`
read it as `None` (unknown).

`load_project_config` returns `Ok(None)` when no `.vlie/project.json`
exists, the model when it parses, and `ProjectConfigError::Unreadable`,
`ProjectConfigError::Malformed` or `ProjectConfigError::InvalidModel`
(naming the path and the reason) otherwise, so a broken model is
reported rather than read as absent. A model whose `version` is newer
than `PROJECT_CONFIG_VERSION` loads with every field this reader knows,
because unknown fields are ignored, and
`ProjectConfig::from_newer_schema` tells a caller to warn that a newer
Vlie wrote it (REQ-1127). Bootstrap warns on a newer schema, suggests
updating Vlie or running `vlie sync --resync` with this version, and
uses its known fields. Read, parse and model validation failures trigger
a warning and convention detection (SPC-0150). `.vlie/project.json` has
one writer, behind `write_project_config` and, for the model a sync
built, `write_synced`: it writes `.project.json.<pid>.<seq>.tmp` beside
the model and renames it over the model, so a killed sync never leaves a
truncated model, and it keeps the user's `working_set` from the model on
disk when the new model has none, even when that model breaks a rule. An
I/O error of the write names the file. `write_synced` returns the model
as written, with that working set. Both check the model as the reader
does, with source paths made relative to the root first, before they
write anything: a model that breaks a rule `load_project_config`
enforces fails with `SyncError::InvalidModel`, whose `ModelViolation`
names the rule, the module, the compilation and the path or archive
index that breaks it, and which writes nothing and leaves the model on
disk as it was. The rules of `refinement::validate` are:

- A source root is relative and holds no `..`. An empty one is read as
  the project root, `.`.
- A module directory holds no NUL and, when relative, no `..`.
- An archive path, its `source_path`, `java_home`, `java_output` and an
  `other_outputs` path are neither empty nor hold a NUL.
- An archive index in `dependency_refs`, `exported_classpath` or a
  compilation's `classpath` lies within `jar_pool`. A compilation there
  names a module of the model. That module may not list the compilation,
  because a build also puts the output of one that holds resources alone
  on a classpath.
- A module id and a compilation name within its module are neither empty
  nor duplicate.
- A compilation dependency and a friend name an existing compilation
  other than their own, a Kotlin variant record names a `group:name`
  library, and Kotlin source set refinement has no cycle. Compilation
  dependencies describe source visibility and may be mutual for mixed
  Java and Kotlin compilations.
- The path of an included or a failed build is neither empty nor holds a
  NUL.

The raw model of a build is checked before the merge by the same rules,
except that `confine_to_root` later drops a module directory with `..`
and a classpath entry whose module no build supplies, and a nested
build's source roots may hold `..`, which the merge resolves. A relative
archive, output or JDK path of a published model starts at the project
root, whatever directory the reading process runs in.

`ProjectConfigError::InvalidModel` carries the same `ModelViolation`.

| Type                | Fields                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ProjectConfig`     | `version`, `model_features`, `synced_at`, `build_system` (`"gradle"`, `"maven"`, or `"bazel"`), `modules`, `jar_pool` (deduplicated shared `DependencyConfig` pool, REQ-8701), `working_set` (module IDs or `*` globs, preserved by `write_project_config`), `module_edges_complete`, `failed_builds` (failed builds, unresolved Maven modules and builds with unresolved Gradle dependencies, giving `.` for the project root; `unresolved_only` marks a build that succeeded, `downloads` lists the downloads that failed, REQ-7067, REQ-8661, REQ-8698), `included_builds` (nested builds recorded for freshness), `build_files` (build-file hashes).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `ModuleConfig`      | `id`, `display_name`, `path`, `source_roots`, `dependencies` (inline list, supported alongside `jar_pool`), `dependency_refs` (`{ ref, scope }` indices into `jar_pool`), `module_deps`, `exported_classpath` (consumer-visible Gradle `Usage.JAVA_API` / `jvmApiElements` classpath), `exported_classpath_incomplete` (omitted when `false`; `true` when resolving the exported API variant failed or dropped unresolved artifacts), `unresolved_dependencies`, `compiler`, `compilations`, `java_module` (`SourcePath` or `Patch`, REQ-6782), `declared_java_module` (plugin-declared JPMS name when no `module-info.java` exists, REQ-6964).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `SourceRootConfig`  | `path` (root-relative), `kind` (`source`, `test`, `resource`, `test-resource`), `language` (`java` or `kotlin`, omitted for resources), `generated` (default `false`), `package_prefix`, `excludes` (Ant-style patterns, REQ-9903).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `DependencyConfig`  | `id` (GAV or absolute path for coordinate-less file dependencies), `group`, `artifact`, `version`, `classifier`, `path` (absolute JAR or class directory), `source_path`, `scope` (default `"compile"`), `direct` (default `true`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `ModuleDepConfig`   | `id`, `scope` (default `"compile"`), `exported` (default `false`), `compilation` (optional target compilation such as `testFixtures`; defaults to `main`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `CompilerConfig`    | `java_release`, `java_source`, `java_target`, `kotlin_version`, `kotlin_api_version`, `kotlin_language_version`, `annotation_processors`, `java_compiler_args`, `java_compiler_command_line` (true for forked `forkOptions.executable` Gradle compiles so class-name operands are kept, REQ-6948), `kotlin_compiler_args`, `kotlin_plugin_ids`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `CompilationConfig` | `name`, `source_roots`, `scopes`, `depends_on`, `friend_compilations`, `friend_module_compilations` (module-qualified friend references), `kmp_depends_on`, `kmp_variants`, `kmp_metadata_visibility`, `kmp_default_source_set`, `target_platform`, `kotlin_compiler_args`, `java_release`, `java_source`, `java_compiler_args`, `java_compiler_command_line`, `java_home` (REQ-9985), `java_output` (class output directory `-d` as reported by Maven or Gradle or explicitly passed by Bazel, absent when none is passed or in older models), `other_outputs` (`{ compiler, path }`, REQ-9991), `source_filter` (`{ includes, excludes }`, Ant-style patterns relative to each root the compilation compiles; it replaces the roots' `excludes` for that compilation alone, REQ-9903), `classpath` (ordered `Archive { ref }` or `Compilation { module, compilation }`, REQ-9995), `classpath_incomplete` (omitted when `false`; `true` when sync could not resolve every dependency or sync a nested build covering this compilation), `generated_sources_incomplete` (omitted when `false`; `true` when a source generator feeding this compilation failed, could not be planned or created, skipped a missing native codegen plugin, or has unavailable declared outputs after an interrupted or skipped Maven lifecycle). |

## Behaviour

The schema accepts `target_platform` (`common`, `jvm`, `android`, `js`,
`native`, `wasm`), `kotlin_compiler_args`, `friend_compilations`,
`friend_module_compilations`, `kmp_depends_on`, `kmp_variants`,
`kmp_metadata_visibility`, `kmp_default_source_set`,
`classpath_incomplete`, and `generated_sources_incomplete` per
compilation. Omitted values default to JVM, inherited compiler
arguments, empty edge lists, no variant record, the all-platform
visibility rule, and `false`, including in version 2 models; `false`
boolean flags are not written. `ProjectConfig::is_complete` requires an
empty `failed_builds`, empty `unresolved_dependencies` and
`exported_classpath_incomplete` `false` on every module, and both
`classpath_incomplete` and `generated_sources_incomplete` `false` on
every compilation, so partial models are never reported as synced or
cached as complete templates (REQ-8698). `incomplete_report` names a
module with an incomplete exported classpath even when that is the only
reason its model is incomplete. `ProjectConfig::incomplete_compilations`
computes the effective incomplete `(module, compilation)` set from
explicit flags, `unresolved_dependencies`, normalized failed nested
build paths, transitive dependents of `generated_sources_incomplete`
producers (along `depends_on`, `friend_compilations`,
`friend_module_compilations`, `kmp_depends_on`, `module_deps`, and
ordered `classpath` compilation entries), and `unresolved_only` failure
reports on models written without per-compilation flags. `kmp_variants`
maps each external module whose selected Gradle variants carry the
`org.jetbrains.kotlin.platform.type` attribute, by `group:module`, to
the names of those variants; plain Java/POM dependencies without that
attribute are omitted and may still resolve as concrete platform
artifacts on the compilation classpath (`SPC-0150`). The reader rejects
a key that isn't a non-empty `group:module` and an empty variant name.
`ModuleConfig::compilation_dependencies` resolves a compilation's
ordered `classpath` archive entries when non-empty and otherwise its
scoped `dependency_refs` and inline `dependencies`, and
`resolve_classpath` registers archives from all three sources and from
`exported_classpath`, so an archive referred to only by an export or
ordered compilation classpath resolves end-to-end. Local edges name
compilations in the same module. Each `friend_module_compilations` entry
names a `{ module, compilation }` reference whose internal declarations
the requesting compilation can read. The reader rejects duplicate or
empty identifiers, invalid paths or archive indices, dangling local
edges and cycles in source-set refinement. An archive with complete
coordinates exposes its group, artifact and version together.
`ProjectConfig::relativize_sources` turns absolute workspace source
roots into `/`-separated workspace-relative paths: it first attempts a
lexical `strip_prefix` against the given root, then strips Windows
verbatim prefixes (`\\?\`, `\\?\UNC\`) and attempts `strip_prefix`
against the resolved root, and falls back to resolving the longest
existing ancestor with verbatim prefixes stripped so absent roots such
as `src/test/java` under symlinked or Windows 8.3 short-path aliases
normalize cleanly. `write_model` runs `relativize_sources` on a clone
for validation before writing the caller's model, and
`load_project_config` runs `relativize_sources` on load for both current
and version 2 models. Model-file paths (`.vlie/project.json`) and
convention-detected source roots join onto the workspace or module
directory via `vlie_core::join_path`, preserving native `Path::join`
semantics on ordinary paths while normalizing relative separators under
Windows verbatim (`\\?\`) roots. Paths outside the workspace and parent
traversal are invalid in standalone and published models; nested Gradle
builds (including `buildSrc`) allow relative `..` source paths during
extraction so `merge_build` can rebase them onto the enclosing root
before `confine_to_root` drops anything that still climbs outside the
outermost workspace. Gradle omits external roots from the module and its
compilations when reading Kotlin source sets directly. Migration treats
empty legacy roots as `.` and discards dangling legacy compilation
dependencies.

Gradle sync inspects the Kotlin extension, source sets, target
compilations and Kotlin tasks. The Kotlin plugin version supplies the
module fallback when no language level is set. Each source set records
its own `languageSettings` (`languageVersion`, `apiVersion`,
`progressiveMode`, `enabledLanguageFeatures`, and
`optInAnnotationsInUse`) alongside any concrete task `compilerOptions`
or `kotlinOptions`, deduplicating opt-in markers across
`compilerOptions.optIn`, `freeCompilerArgs`, and `languageSettings`.
Source-set-only `languageSettings` stay local to their declaring
compilation and are never copied into `module.compiler` defaults; only
`main`'s concrete compile task arguments populate module defaults, which
a source set with neither a task nor any recorded arguments inherits.
Gradle reads compiler options through `compilerOptions` or
`kotlinOptions`, library paths, friend paths and compiler plugins.
Friend paths are matched by normalized absolute path against an index of
Kotlin task destination directories and reported in producer compilation
order. A failure to read a destination belongs to the compilation owning
the task. For Android, the selected variant determines the Kotlin task,
compiler plugin classpath, KSP and KAPT directories, BuildConfig,
ViewBinding and R.jar for each compilation. For example, the debug
variant supplies `compileDebugKotlin` for `main` and
`compileDebugUnitTestKotlin` for `test`. Gradle reads plugin options
from `allOptions()` or the legacy arguments list. For each multiplatform
compilation whose target is not common, the init script resolves the
compilation's `compileDependencyConfigurationName` configuration and
records in `kmp_variants` every external module whose selected variants
carry the `org.jetbrains.kotlin.platform.type` attribute, with those
variants' display names, sorted, including artifactless platform
components. With experimental interlibrary resolution, a selected common
metadata fallback variant is excluded from the platform record, as it is
from the plugin's visibility calculation. A configuration that can't be
resolved leaves no record. Absence of a library from a present record
means the compilation did not resolve that library. For a common
compilation, the init script records `kmp_metadata_visibility` as
`resolved-platforms` or `all-platforms` from the consuming Kotlin Gradle
plugin version and resolution strategy. Standard resolution through
Kotlin 2.3.10 uses `resolved-platforms`; Kotlin 2.2 through 2.3.10 use
`all-platforms` when experimental interlibrary resolution is enabled,
and Kotlin 2.3.20 and later use `all-platforms` for both strategies. The
script reads `kotlin.internal.kmp.kmpResolutionStrategy` and, for Kotlin
2.3, `kotlin.internal.kmp.enableUKlibs` to select the experimental
strategy. When neither the optional plugin version property nor the
fallback helper yields a version, the field is absent; absent fields in
project models use `all-platforms` (SPC-0730). The init script sets
`kmp_default_source_set` on a source set whose target is not common and
that is the default source set of a target compilation, such as
`jvmMain` or `androidDebug`; a source set the build links into several
compilations, such as `androidMain`, an intermediate source set, and a
common source set keep it `false`. It logs and reports failures per
target, source set or compilation and keeps the remaining model. Absence
of the optional plugin version property or fallback helper class is
silent. Failure to read an existing version API is reported against the
module's Kotlin extraction with its cause and marks its compilations
incomplete. Non-archive target artifact tasks (such as Kotlin/Native
binary tasks lacking `archiveFile`) are skipped without recording a
target resolution failure. Reading a Kotlin compilation task's
`libraries` property uses lenient per-part resolution
(`vlieResolvableFiles`) and reports getter or provider failures per
compilation. The model invocation schedules the direct producers of
task-backed library providers, including native distributions, metadata
archives, and transformations. Preparation skips configuration and
artifact-view build dependencies, compiler task prerequisites, and
same-project compilation archives owned by an analyzed compilation. A
failed producer never discards already-resolved libraries or aborts
extraction of `kmp_default_source_set`, `kmp_variants`, or generated
source roots. Owned outputs become module edges, and intra-module
outputs add local `depends_on` edges. A custom outgoing JAR that
packages one source set's class output also names that compilation,
regardless of its task or configuration name. The archive's declared
class-output writers identify the source set before existing class files
are inspected. Those files must agree with the single owner. Inherited
outgoing artifacts participate in the lookup. An archive with multiple
or unknown owners stays on the binary classpath. For Kotlin
Multiplatform, each artifact belongs to one variant of its producer: the
metadata target's single archive to its root source set (`commonMain`,
else the first source set by name without a parent among the target's),
a JVM archive to the JVM compilation, and an Android variant's class
archives to that variant's compilation. A consumer source set reads the
first resolvable compile classpath configuration of its own compilation
(`jvmCompileClasspath`, the Android variant's `debugCompileClasspath`),
so it reaches the producer variant Gradle selected for it. Android
Kotlin compilations with compiler task libraries read those libraries,
including the artifact variant the Android plugin selects. Resolution
keeps available artifacts with their module coordinates and reports
unresolved components. A readable empty library collection uses the
compile configuration. A shared source set reads the first resolvable
configuration among its compile classpath,
`ResolvableDependenciesMetadata`, `DependenciesMetadata`, and
`ImplementationDependenciesMetadata`. A common source set with source
roots for which Gradle exposes neither a resolvable metadata
configuration nor task libraries records a resolution failure and is
marked `classpath_incomplete: true`, as is any compilation named in
`vlieResolutionFailures` (including its annotation processor
configuration or a module-wide `kotlin`/`android` failure). During
`vlieGenerate`, the init script emits generator-to-source-set ownership
markers (`vlie-generator-owner`) and skipped native codegen markers
(`vlie-generator-skipped`); any compilation whose source generator
failed, could not be created or planned, or skipped a missing native
protoc plugin (even when the fallback retry succeeds or a later model
retry runs) is marked `generated_sources_incomplete: true` and recorded
in the root `failed_builds` entry. Java and Android `vlieGenerate` share
one compile-task prerequisite filter that keeps cross-project archive
tasks, source producers of the compile task, tasks writing into the
source set's directories, and same-project tasks that do not
transitively reach a Java or Kotlin compile task; per-prerequisite
resolution failures emit `vlie-generator-warning:` without dropping
later prerequisites. A Java or Kotlin compile task (`compileJava`,
`compileKotlin`, and source-set, KMP, or Android variants) that fails
solely on user source compilation errors (including `-Werror`) does not
mark its compilation or the build incomplete during generation or model
extraction. Non-analyzed language compilers such as `compileGroovy` and
`compileScala` still mark their compilation
`generated_sources_incomplete: true` when they fail, because their
compiled bytecode is their only declaration source. Processor-bearing
`JavaCompile` tasks run with `-XDrawDiagnostics` during `vlieGenerate`
so annotation processor failures (uncaught exceptions, processor loading
errors, and both located and unlocated `Messager` errors reported under
`compiler.err.proc.*`) and non-compilation task failures still mark
their owning compilation `generated_sources_incomplete: true`. When an
ignored compile failure prevents Gradle from starting a downstream
registered generator or processor-bearing compile task (recorded via
`vlie-generator-dep` task-graph edges), only that blocked owner task's
compilation is marked `generated_sources_incomplete: true`. Global
generation invocation errors or root `:vlieGenerate` planning failures
mark all compilations in the build `generated_sources_incomplete: true`.
An independent non-task failure remains global even when an ignored user
compilation error accompanies it; an owned planning failure retains its
task attribution. Generation failure attribution is persisted beside
`.vlie/sync-output.json` in `.vlie/sync-generation.json` through the
shared atomic publication protocol (SPC-0170) until publication or
discard so interrupted model recovery preserves generator
incompleteness. Sync persists attribution before starting the model
task. A malformed sidecar causes the interrupted model to be discarded
and rebuilt. Failures to save the outcome are logged. Android boot
archives carry a path without Maven coordinates. compilations share the
selected variant's boot classpath. When the Android plugin cannot supply
it, sync looks for the configured compile SDK in the plugin SDK
directory, `local.properties`, or the Android SDK environment variables.
A missing required platform is reported against each affected
compilation and marks its classpath incomplete. An installed SDK for a
different API level cannot satisfy that platform requirement.

`kotlin_version` is the version of the Kotlin compiler that builds the
module, with its patch number: in Gradle the `compilerVersion` of the
`kotlin` extension where the build sets one, else the version of the
Kotlin Gradle plugin, and in Maven the version of `kotlin-maven-plugin`.
The two are read apart, so a plugin whose version can't be read leaves a
stated `compilerVersion` in place. It stays absent where the build
states neither, or states a `compilerVersion` that can't be read.
Bootstrap reads it into the Kotlin options of each compilation of the
module (`KotlincOptions::compiler_version`), where an absent or
unreadable version is an unknown compiler (SPC-0180, REQ-1176).

Maven sync reads the effective `kotlin-maven-plugin` configuration for
arguments, JVM target, plugins and plugin options and checks for KAPT
executions. Source directories declared on `kotlin-maven-plugin`
executions are classified per execution by the execution's goals and
unioned by compilation role: main compilation and processing goals
(`compile`, `kapt`, `js`, `metadata`) contribute to the main
compilation, `test-*` goals (`test-compile`, `test-kapt`, `test-js`,
`test-metadata`) contribute to the test compilation, and non-compilation
utility goals such as `script` or executions without `<goals>`
contribute to neither. An execution with `<sourceDirs>` contributes
those directories, while an execution without `<sourceDirs>` (or a role
with no matching executions) contributes the role's default roots
(`src/main/kotlin` or `src/test/kotlin` plus existing Java roots of that
role), so a `kapt` or `test-kapt` execution with `<sourceDirs>` never
drops the default Kotlin root of a `compile` or `test-compile` execution
without `<sourceDirs>`. Kotlin source directories under the module's
build directory are marked `generated: true`. Maven applies the
effective execution arguments once, resolves generated KAPT directories
relative to each module and grants test compilations friend access to
main. The plugin's `languageVersion` and `apiVersion` default to the
`kotlin.compiler.languageVersion` and `kotlin.compiler.apiVersion`
properties of the effective POM, and a configured value wins. Workspace
bootstrap resolves a synced file's Kotlin target as SPC-0180 specifies:
the `-language-version` argument of the file's compilation or module,
then `kotlin_language_version`, then the major and minor numbers of
`kotlin_version` (a Gradle plugin release such as `2.0.0` reads as 2.0),
and the latest Kotlin version when none is declared. Compiler plugin
presets supply plugin IDs and options. Only actual compiler plugin paths
use `-Xplugin`.

Kotlin friend archive paths use comma-separated `-Xfriend-paths`. A
compilation sees internals of its refinement ancestors, their friends
and its own friends, including the source sets those friends refine.
Friendship itself is not transitive. All compilations in the module
share one archive coordinate map.

### Convention detection (Tier 1)

A debug `project_detection` stage span records the root and a zero
source-file count (SPC-0150, REQ-8875).

`detect_project(root)`
(`crates/workspace/vlie-project-model/src/detector.rs`) inspects the
filesystem through `WorkspaceSource` without executing any build tool
(REQ-8720):

- Detects Gradle (`build.gradle(.kts)` or `settings.gradle(.kts)`),
  Maven (`pom.xml`), or Bazel (`MODULE.bazel`, `WORKSPACE.bazel`, or
  `WORKSPACE` regular file matched case-sensitively), returning `None`
  when none is present. Gradle takes precedence over Maven, and Maven
  over Bazel.
- Discovers the root and, for Gradle or Maven, immediate module
  directories containing regular build descriptors, sorted by path.
  Maven selects Maven descriptors, Gradle selects Maven or Gradle
  descriptors, and Bazel has only the root convention module.
- Discovers standard source and resource roots (`src/main/java`,
  `src/main/kotlin`, `src/test/java`, `src/test/kotlin`, and resource
  directories).
- `detect_versions` reads each candidate build file once for both Java
  and Kotlin versions, trying `build.gradle.kts`, `build.gradle`, then
  `pom.xml` in order and returning on the first file where either
  language matches (defaulting both to `None`). It skips unreadable
  files and files over 4 MiB, and decodes the text lossily. It performs
  a regex scan for Java versions
  (`sourceCompatibility`/`targetCompatibility`/`jvmTarget` in Gradle;
  `maven.compiler.release`/`source`/`target` in Maven) and Kotlin
  language versions (`languageVersion` in Gradle `kotlinOptions`;
  `kotlin.compiler.languageVersion` in Maven, REQ-9502). Tier 1
  intentionally remains a bare regex scan without XML parsing even
  though `vlie-sync-maven` uses `roxmltree` for Tier 2 effective-POM
  parsing.

### Sync orchestration, classpath hashing, and capture

`sync(root, options)`
(`crates/workspace/vlie-sync-dispatch/src/sync/mod.rs`) orchestrates
Tier 2 extraction (REQ-8721):

1. **Build-tool selection**: Uses `--build-system` if supplied,
   otherwise the tool the published model was synced with while the root
   still holds that tool's descriptor or wrapper, otherwise detects
   Gradle, Maven, Bazel, or a local `gradlew`/`mvnw` wrapper.
   `vlie sync` supports only build tools that own and vouch for their
   dependency and compilation model (Maven, Gradle, and Bazel), because
   conformance against `javac` depends on compiling against a
   tool-vouched model. Ant owns no dependency model (scanning
   `build.xml` and JARs on disk yields an unverified guess that flattens
   compile tasks), and NetBeans `nbproject/` describes Ant builds, so
   directories with none of Maven, Gradle, or Bazel fail with
   `SyncError::NoBuild` (`no Maven, Gradle, or Bazel build found`) and
   write no `.vlie/project.json` (REQ-8704). When `vlie sync` returns
   `SyncError::NoBuild`, `vlie check` still analyzes the directory as an
   unsynced directory (via convention detection or the workspace
   catch-all) without module boundaries or a synced classpath. Adding
   another build tool requires both a concrete user or corpus target and
   a mechanism to obtain a tool-vouched classpath rather than scanning
   JARs on disk.
2. **`javac` capture setup**: Finds the JDK the build runs on
   (`vlie-sync-core/src/jdk.rs`): a `JAVA_HOME` whose `bin` holds a
   javac, else the JDK of the `java` on `PATH`, else the JDK of the
   `javac` on `PATH`. The directory above a tool's canonical `bin`
   counts as its JDK only when it holds a javac and a `release` file
   naming a Java version. A `java` that sits in no such JDK, as a
   version manager's shim does, is run in the build root with
   `-XshowSettings:properties`, and the `java.home` it reports (its
   parent when that is JDK 8's nested `jre`) is taken when it holds a
   javac. That run obeys the sync's timeout and cancellation. When no
   JDK is found, the project model is still published and the capture's
   `off` reason names each step that failed. Compiles the bundled
   `tools/vlie-capture/VlieCapture.java` plugin once per JDK into Vlie's
   cache (`CaptureKit::prepare`), with the diagnostic handler of
   `report/` or `report-ready/` beside it, because from JDK 26 javac's
   handlers apply the lint options, under a name that covers the
   plugin's source, the JDK's directory and its `release` file, and
   gives each sync a capture directory of its own under the temporary
   directory, which only the user can read and the sync removes when it
   ends. A directory that other users can open, or a link to one, is not
   used. A build that isn't captured gets no `VLIE_CAPTURE_DIR`, also
   when the sync's own environment has one.

   javac's internals differ between JDKs, so a compile is captured with
   a plugin built by the JDK whose javac runs it
   (`CaptureKit::for_jdk`). All of one sync's compiles write into its
   one capture directory and reach one `.vlie/captured.json`. A nested
   Maven build whose host JDK differs from the sync's gets a plugin and
   wrapper of that JDK. Only Gradle knows the JDK of a compile task, so
   the init script asks for its plugin when the task starts: the JDK is
   the one of its fork's `javaHome`, else of its fork's `executable`,
   else of its `javaCompiler`, which a toolchain chooses, else the one
   Gradle runs on. For a fork's own JDK Gradle runs the `javac` command,
   so the plugin's JVM options carry `-J` there. The task writes the
   JDK's home as `<name>.request` into the capture directory, and the
   sync answers it while the build runs
   (`vlie-sync-core/src/capture/exchange.rs`) with `<name>.answer`, the
   plugin's class directory and the options of the JVM that runs javac.
   Each JDK is asked for once per build. The answer is published
   atomically through a unique staging file. A failed answer write
   signals the waiting launcher; a canceled plugin build is not a plugin
   failure. The end of the build stops a plugin build that still runs. A
   JDK older than 17, one whose version isn't known, or one whose javac
   doesn't compile the plugin within 120 seconds or the sync's timeout,
   gives no plugin: what it compiles runs as the build defines it,
   uncaptured, and `off` says why once for each JDK. A task that gets no
   answer within 600 seconds, or whose request fails in any other way,
   compiles uncaptured in the same way.

   During sync compiles, Gradle attaches the plugin via the init script
   and Maven invokes it via a forked compiler wrapper script bound to
   the sync's capture directory through Maven's compiler executable
   argument. The launcher carries the capture directory independently of
   the Maven process environment, so a persistent Maven Daemon captures
   the current sync as well.

   A sync that runs the build again after a failed attempt keeps what
   other builds of the sync captured and records each compilation once,
   from the run that compiled it last.

   The lines a compile writes are untrusted. The sync reads each
   canonical source a diagnostic names once, reusing the first content
   and hash for subsequent aliases, and drops a diagnostic whose key
   isn't javac's, whose file isn't in the project, or whose position
   lies outside the file or doesn't fit the record. A capture file that
   ends early or can't be read is an `off` reason. Capture files and
   retry headers are read through regular-file handles that refuse
   links. A linked or special request file receives a failed answer
   without reading its target or waiting on a pipe. Such a retry header
   does not discard an earlier capture. A retry header must explicitly
   identify a compilation before its output can replace earlier captured
   diagnostics. `CaptureCollectionSource` supplies no-follow reads, the
   first source observation, retry removal, kit disposal and record
   publication. Captured diagnostics and processor-generated class files
   that pass are written to `.vlie/captured.json` through the shared
   atomic publication protocol (SPC-0170): each `CapturedCompilation`
   holds a `generated` array of `{ "name", "file" }` entries validated
   at the trust boundary to have a valid binary class name and an
   existing `.class` file inside the project root, excluding final-round
   files (`proc.file.create.last.round`). A compiling sync replaces
   `.vlie/captured.json`, while a non-compiling sync preserves the
   existing capture until `vlie sync --build`, except that a
   non-compiling sync with capture on replaces a `disabled` record with
   a `CapturedModel::off` reason saying the build compiled nothing, so
   nothing was captured, and that a changed source file or a clean build
   captures it. If the plugin cannot be built, a
   `CapturedModel::without_plugin` record explains why capture is off,
   and non-empty `CapturedModel::off` reasons are printed as warnings by
   `vlie sync` and logged by `vlie lsp` (REQ-6950). When the record
   can't be written, the sync still succeeds with its model and warns
   that an earlier sync's diagnostics may still show.

   **Capture policy (`SyncOptions::capture_mode`, REQ-6951)**:
   `CaptureMode::Enabled` (the default) behaves as above;
   `CaptureMode::Disabled` is chosen by `vlie sync --capture off` and by
   the editor setting `vlie.captureBuildDiagnostics`. The capture is an
   overlay on compiles the sync runs anyway: Maven's `test-compile` or
   `package` phase and Gradle's `vlieGenerate` task produce the model's
   generated sources and class output with or without it, and only
   `CaptureKit::prepare` (a `javac` invocation to build the plugin),
   Maven's forked-compiler arguments and the capture directory the
   Gradle init script reads exist solely for capture. With capture off,
   `with_capture` makes no kit and discards one the caller supplied, so
   none of these run and the model is identical. `.vlie/captured.json`
   is read only for compiler diagnostics and processor-generated class
   validation, so the model needs none of it. A sync with capture off
   publishes a `CapturedModel::disabled` record (`"disabled": true`, no
   compilations, no `off` reasons), replacing the earlier record even
   when the sync compiled nothing, and reports
   `Build compiler diagnostics are not captured (capture is off)`
   through the progress sink; `CapturedModel::report` stays `None` for
   it, so only a capture that failed produces the warning of REQ-6950.
   The capture mode is part of `SyncRequest`, so syncs with different
   policies never take each other's result, and the trust check runs
   before either policy starts a build (REQ-0756). The sync `vlie check`
   starts when a build file changed carries the mode of the last sync,
   read by `last_capture_mode` from the `disabled` record, so a user who
   turned capture off isn't captured by it. The language server reads
   `vlie.captureBuildDiagnostics` for each sync and logs
   `project sync of <root>: build compiler diagnostics are not captured (capture is off)`
   at `Info` through `window/logMessage`, because its tracing filter
   drops the sink line. Maven's compiler recompiles only what changed,
   so a sync that turns capture back on over a built project finds
   nothing to compile and records the `off` reason above; Gradle's
   `vlieGenerate` always compiles, so it captures at once.

3. **Nested-build merge and the single write**: The root build's tool
   gives its model in memory (`extract_with_process` in either backend,
   an `Extracted`), `nested::merge_nested_builds` syncs eligible nested
   builds and merges them into it, recording each one that failed, and
   only then does `sync` write `.vlie/project.json`, once
   (`Extracted::write`). A nested build's timeout or missing JVM ends
   the whole sync rather than becoming a `failed_builds` entry
   (`SyncError::ends_sync`), and the same holds for every best-effort
   run inside one build's sync, because the next run would meet the same
   hung tool or absent JVM. A sync that ends this way has written
   nothing at the root, because the root build's model alone would read
   as complete while missing every nested build (REQ-8698): a plain sync
   leaves the model it found untouched and a resync leaves none.
   `sync_gradle` and `sync_maven` sync one build alone, merging no
   nested build, and write its model the same way.
4. **Default-build operational guardrail**: Default-build sync
   (including source generation) targets full sync of the five projects
   `bench daemon` measures within 3x baseline wall time (minimum of 5
   runs). Unbuilt files remain in the workspace so navigation into test
   inputs and inactive-profile modules continues to work while
   `Error`-severity diagnostics are dropped.
5. **Working-set preservation**: `sync`, `sync_gradle` and `sync_maven`
   all write through `publish` and `write_synced`, which gives a model
   synced with no working set the one the model on disk names, so a sync
   keeps any user-configured `working_set` in `.vlie/project.json`, and
   the `ProjectConfig` each of them returns is the model as written,
   working set included. Under `--resync` the file is removed before the
   build runs, so the sync writes the working set it kept from the
   discarded model into the new one; a resync that fails loses it along
   with the model.
6. **Classpath resolution and fingerprinting**: `resolve_classpath`
   (`crates/workspace/vlie-sync-core/src/resolve.rs`) reads both
   `jar_pool`/`dependency_refs` and inline `dependencies`, including
   archives referenced by exported and ordered compilation classpaths
   (producing identical per-module JAR sets and source roots, REQ-8701),
   deduplicates by resolved path (preserving distinct classifier
   variants and retaining the first available source attachment),
   fingerprints each entry with `xxh3_128` (`compute_jar_hash`) over an
   archive's bytes, or a class directory's sorted relative paths and
   content hashes for `.class` files and direct
   `META-INF/services/<service>` descriptors (REQ-8660), includes
   unanalyzed `other_outputs` directories (REQ-9993), and returns a
   `ResolvedClasspath` whose `unresolved` list names each archive it
   left off (a missing path, an unreadable archive, or an invalid
   archive index or a failed fingerprint of an observed compiler output
   directory) instead of failing or dropping it silently, for the caller
   to report (REQ-8661). Before inspecting a resolved archive,
   `ResolvedJar::open` reopens it through the active filesystem scope. A
   class directory yields no file handle; an unreadable or removed entry
   produces `UnresolvedArchive::Unreadable`.
7. **Progress and warning reporting**: `vlie-sync-dispatch` prints
   nothing itself. It hands every human-readable sync progress and
   warning line (including `Maven run:` and `Maven build phase:`,
   REQ-9515) to the callback attached via `SyncOptions::with_progress`,
   and logs the line through `tracing` only when no callback is
   attached, so a command that also writes `tracing` to stderr shows
   each line once; structured events, such as a Gradle model salvaged
   from a failed run, always go through `tracing`. `vlie sync` and
   `cargo xtask check-corpus` each attach a stderr writer, so CLI
   output, the corpus harness's log, and server-comparison build-phase
   parsing (REQ-3983) receive the lines, while `vlie lsp` leaves the
   callback unset so background syncs write exclusively to the tracing
   log.

The workspace store fingerprint (`cache_identity.rs`, SPC-0175) covers
the serialized project model (without its sync timestamp, build-file
freshness digests, `unresolved_only` entries, root failure entries, or
volatile build-tool error text, while retaining sorted normalized
non-root failed nested build paths and the model-derived
`incomplete_compilations` set), the convention model with module paths
relative to its root and modules sorted by path, the feature and release
of explicitly selected compilation JDKs, and configured language target
versions. Every path in the model that lies in the worktree, a source
root, an output directory or one inside a compiler argument alike,
counts from the worktree's top directory. The same holds for a
convention module outside the workspace root. Worktrees synced with one
model thus have one fingerprint. The match covers a whole path only
(`vlie_core::replace_root`), and accepts each spelling of a Windows
directory: with or without the verbatim prefix `\\?\`, with either
separator, and in any case. A path outside the worktree counts as
written.

### Sync messages

`vlie sync` and the in-process sync in `check-corpus` write sync events
to standard error. Each line starts with the message, followed by any
named fields in order. There is no timestamp, log level or target
prefix.

- For each distinct warning from the model run about a repository named
  `jcenter` or hosted at `jcenter.bintray.com`, sync prints
  `Warning: <project> resolves from JCenter, which is read-only; an artifact it no longer serves stays unresolved`.
- Before retrying generation without missing native plugins, sync prints
  `Warning: protoc plugins whose executable is missing (<task and plugin list>); generating without them.`.
  A generator failure without only user-compile errors prints
  `Warning: some of the build's source generators failed; their output is missing from the model.`.
  A generator invocation that cannot run prints
  `Warning: the build's source generators did not run: <error>`.
- For each generator the Gradle init script cannot create or resolve,
  and each task generation leaves out because Gradle cannot plan it,
  sync prints `Warning: <message>`, naming the project or task and the
  cause.
- Each Maven invocation reports
  `Maven run: <goals and phases>, <seconds> s`. The compile decision
  produces a separate `Maven build phase: skipped, <reason>` or
  `Maven build phase: ran <goal and outcome>, <seconds> s` line
  (REQ-9515).
- After nested builds merge, sync prints
  `Warning: module <id> could not resolve dependency <coordinate>` for
  each entry remaining in `unresolved_dependencies`. Maven recovery
  populates these entries. A Gradle model records the dependencies its
  lenient resolution left out as a `failed_builds` entry (see Model
  extraction), not as `unresolved_dependencies`.

### Gradle sync

`extract_with_process` (`crates/workspace/vlie-sync-gradle/src/lib.rs`)
returns the build's model in memory by running a bundled Groovy init
script written to a per-invocation temporary directory (`InitScript`,
cleaned up on drop). Launcher and release discovery live in `wrapper.rs`
of `vlie-sync-gradle`, JVM selection in `jvm.rs`, invocation in
`invocation.rs`, model execution in `model_run.rs`, and recovery,
merging and post-processing in `model.rs`.

- **Wrapper and JVM compatibility**: Searches upward from the resolved
  build root to the resolved project root (both with Windows verbatim
  prefixes stripped) for `gradlew`/`gradlew.bat` (the batch file first
  on Windows, the shell script first elsewhere, returning a canonical
  path without a Windows verbatim prefix), falling back to `gradle` on
  `PATH`. Only regular-file wrappers, including links resolving to
  regular files in the permitted trust boundary, are eligible.
  Nonregular candidates are skipped before trying the next launcher.
  Reads the Gradle release from
  `gradle/wrapper/gradle-wrapper.properties` (`distributionUrl`), using
  Java properties syntax and the last assignment when the property
  occurs more than once, including ZIP archive names without a `-bin` or
  `-all` classifier, or from the distribution directory of the
  canonicalized installed launcher. Both the main and `buildSrc` model
  runs use this release detection. Installed Gradle discovery searches
  explicit mise and Gradle wrapper-cache roots independently, even
  without a user home. A completed distribution needs a regular launcher
  whose directory names a release. Windows JDK installation roots are
  derived from the sync environment's Program Files variables. JDK
  candidates need a regular compiler, launcher and valid UTF-8 release
  file. Sync passes `--no-parallel`, `-Dorg.gradle.warning.mode=summary`
  (so a build's `org.gradle.warning.mode=fail` does not fail Vlie's own
  tasks), `-Dorg.gradle.isolated-projects=false`, and passes
  `--no-configuration-cache` for Gradle >= 6.6 (and whenever the Gradle
  release is unknown, such as when neither the wrapper nor the installed
  distribution directory names a release). Advertises locally installed
  JDKs through `org.gradle.java.installations.paths` where the build
  does not specify those paths, so Gradle compile tasks satisfy
  toolchain requests: as a system property (`-D`) from Gradle 9.2, where
  the project property is deprecated and would fail a build running with
  `org.gradle.warning.mode=fail`, and as a project property (`-P`) on
  older releases and ones of unknown version.
- **Process lifetime**. Generation, model extraction, retries, nested
  builds and `buildSrc` use `--no-daemon` and
  `-Pkotlin.compiler.execution.strategy=in-process`. Each sync directs
  Gradle to a private daemon registry in the init script's temporary
  directory. If Gradle creates the registry, Vlie runs `--stop --quiet`
  against that registry on the selected JVM before returning, including
  on failure. Cleanup failure leaves the sync result intact. Verbose
  invocation messages omit configured Gradle project property values.
- **Dependency verification (REQ-9762)**. When Gradle 6.2 or newer (or a
  wrapper of unknown release) reports `Dependency verification failed`,
  exits unsuccessfully and writes no model, Vlie checks whether the
  enclosing wrapper's build has `gradle/verification-metadata.xml`
  (comparing canonical included-build and wrapper directories with
  Windows verbatim prefixes stripped). If so, it retries generation and
  model extraction once from that build. The init script selects the
  included build by canonical directory, runs its generators across all
  subprojects and writes only its model. Gradle verifies dependencies
  under the enclosing build's policy. A failure to plan an included
  project classpath producer can replan the enclosing retry before the
  final verdict. A failed retry without a model preserves the original
  verification error, including when a long preamble precedes it. A
  failed nested build appears in `failed_builds` and leaves the outer
  model available.
- **JVM compatibility retry (REQ-8699, REQ-0996)**: Gradle always tries
  `JAVA_HOME` first and switches JVMs only after a failure (never
  preemptively from the compatibility table), so builds whose Gradle
  predates `JAVA_HOME` but succeeds anyway (for example, Gradle 8 on
  Java 25) stay on `JAVA_HOME`. Because
  `org.gradle.java.installations.paths` satisfies compile-task
  toolchains rather than settings-plugin or buildscript resolution
  (which runs on the Gradle daemon's own JVM), sync retries by changing
  the daemon's `JAVA_HOME` and carries any chosen `JAVA_HOME` forward to
  `vlieProjectModel` and `buildSrc` sync:

1. **Message-based upward retry (`fitting_java_home`)**: Runs first and
   fires only on Gradle's explicit stderr message
   `"requires at least JVM runtime version <N>"` (`required_jvm_major`),
   never speculatively on generic failures. `java_home_at_least` picks
   the smallest installed JDK `>= N` rather than the newest available
   because newer JDKs break the Groovy compiler bundled in older Gradle
   releases. Candidate JDK versions are read from `<home>/release`
   (`JAVA_VERSION="..."`, handling both `1.8.x` -> 8 and `N.x` -> N)
   across canonicalized, deduplicated installed homes. Discovery shares
   system installation roots and bundle layouts with analysis
   (`SPC-0740`), including macOS `Contents/Home`, Linux install
   directories, and Windows vendor directories. It also checks
   `JAVA_HOME`, the first Java launcher on `PATH`, SDKMAN's
   `~/.sdkman/candidates/java` and `SDKMAN_DIR/candidates/java`, and
   mise's `installs/java` under `MISE_DATA_DIR`, `XDG_DATA_HOME/mise`,
   Windows `LOCALAPPDATA/mise`, or `~/.local/share/mise` in that order.
   Home discovery uses the sync environment's home directory. A
   candidate must have `bin/java` or `bin/java.exe`, `bin/javac` or
   `bin/javac.exe`, and a readable `release` file naming its Java
   feature version. When the launcher resolves to Java 8's nested `jre`,
   discovery uses its enclosing JDK if that home satisfies these checks.
   Homes are sorted by feature version and path. When no installed JDK
   satisfies `>= N`, the original `SyncError::GradleFailed` stands
   without a retry.
2. **Compatibility-table downward retry (`supported_java_home`)**: Fires
   when Gradle reports an unsupported class file major version or when
   the model run writes no `.vlie/sync-output.json` on a JVM outside
   `GradleRelease::running_java` (handling failures such as Gradle
   5.5/6.0.1 Groovy `Verifier` init errors on Java 25 that name no Java
   version). `GradleRelease::running_java` enforces floor Java 17 for
   Gradle >= 9 and Java 8 for earlier releases, maps releases 4.3–9.8 to
   Java 9–27 per Gradle's Java Compatibility table, and leaves releases
   newer than the table's last row unbounded (`u32::MAX`) so a stale
   table never blocks newer Gradle releases. When the release is unknown
   (`None`), only message-based retries apply. On any JVM change after
   model failure, `vlieGenerate` re-runs before `vlieProjectModel` so
   both execute on the same JVM.

- **Interrupted-run recovery and salvaged models**: The model run writes
  `.vlie/sync-output.json`, which is removed once `.vlie/project.json`
  is written, after the nested builds have synced, so its presence means
  an earlier sync didn't finish: the process was interrupted, or a
  nested build's timeout or missing JVM ended the sync. A sync that ends
  with `SyncError::InvalidModel` removes the raw models of its attempt,
  so the next sync runs Gradle again instead of recovering a model that
  was rejected. Without `--resync`, a `sync-output.json` that passes
  decoding and model validation is recovered without running Gradle when
  any persisted generation sidecar also decodes. A malformed or invalid
  model or malformed sidecar causes both files to be removed and Gradle
  to run. Read errors are reported as I/O errors. Under `--resync` both
  files are removed unread. If Gradle exits non-zero after writing a
  valid model (for example, deprecation warnings promoted to errors),
  `sync_gradle` warns and keeps the model; if it exits non-zero leaving
  an unparseable `sync-output.json`, the corrupt file is removed and the
  Gradle/network error stands. A failed run reads no output an earlier
  run left, because the stale file is removed before the run. A new run
  record is written only after that removal succeeds. A recovered or
  salvaged model goes through the same post-processing as a clean one
  and gains a `failed_builds` entry with `path` `.`: the error lines of
  the failed run, or for a recovered model a note that it came from an
  interrupted sync and that `vlie sync --resync` rebuilds it, so neither
  is ever complete (REQ-8698).
- Recovery requires a matching recorded request and build-file digests.
  A resync always reruns Gradle.
- **Source generation (`vlieGenerate`)**: Runs before `vlieProjectModel`
  with `--continue` (REQ-9761), targeting per-subproject
  source-directory producers, `compileJava` tasks for source sets with
  annotation processors, non-`javac` compiler tasks (`other_outputs`,
  REQ-9991), cross-project archive tasks required by `compileJava`, and
  same-project non-compile prerequisite tasks. Targeting these tasks per
  subproject rather than running whole-project `classes` avoids turning
  sync on large multi-project builds into a multi-minute full build that
  fails without every toolchain; best-effort `--continue` lets failing
  generators drop only their own output without blocking
  `vlieProjectModel` for the remaining subprojects (REQ-1129). The init
  script looks up the Kotlin ksp/kapt generator tasks by name and
  realizes each on its own, so an unrelated lazily registered task that
  throws on creation never fails `vlieGenerate`, and it resolves the
  producers of each source set's source directory sets (all sources,
  Java, resources, and Groovy, Kotlin and Scala where present)
  separately, falling back to one entry at a time, read from Gradle's
  source directory set, when a set fails to resolve. Explicit
  depth-first worklists track visited source entries and prerequisite
  tasks by identity, keeping dependency order through shared or cyclic
  graphs. A generator that cannot be created or resolved drops its own
  output (the whole set's where Gradle exposes no entry list), and the
  init script writes it to standard error as `vlie-generator-warning:`
  with the project path and the task or source set name. When the Java
  compile task's prerequisites cannot be resolved together, its
  `dependsOn` entries are resolved one at a time and each failure is
  written the same way; a prerequisite declared only as a task input is
  then not run for it. A compile task that depends on a broken
  generator, in its own project or another, fails Gradle's planning of
  the whole run before any task executes, so the sync reruns generation
  with `--exclude-task` for the absolute task path Gradle names. It
  allows at most 16 exclusions in one run, including any native
  fallback. The last failure is attributed even when the exclusion limit
  prevents another retry. The sync tasks `vlieGenerate`,
  `vliePrepareClasspath`, and `vlieProjectModel` cannot be excluded.
  That compile task, and so its annotation processors or compiler,
  produces no output, while the other collected generators run. The sync
  reports each warning once, whether or not the generation run succeeds,
  because Gradle's quiet mode hides its own logging.
- **Model extraction (`vlieProjectModel`)**: The same invocation first
  schedules `vliePrepareClasspath`, which walks Kotlin compilation
  library collections to find direct producers of task-backed providers,
  including providers nested in callable file collections and output
  paths readable before their contents exist. It skips configurations,
  artifact views, and compilation task prerequisites. This includes
  Kotlin Multiplatform and Android Kotlin compilations. An incompatible
  Kotlin plugin getter, including a linkage error, is isolated at its
  target, compilation, source set, or library input during preparation.
  Other elements still contribute producers, and model extraction
  reports the unreadable elements. The model task is ordered after
  preparation and `--continue` allows the independent model task to
  extract available inputs after a producer failure. If Gradle cannot
  plan the dependencies of a named producer, sync excludes that task and
  retries preparation, recording the failure even when extraction
  succeeds. Model extraction runs serially (`--no-parallel`) on
  `rootProject` only, modeling every source-bearing or bytecode-bearing
  subproject rather than subsetting at sync time so `vlie check` indexes
  the whole tree. A build-scoped index records declared source-set class
  directories and archives, selected Kotlin and Android variant outputs,
  and build-directory owners. Artifact ownership uses exact normalized
  paths and then the nearest variant directory ancestor. Missing outputs
  without a declared writer use the deepest containing build directory,
  retaining every project sharing it. Standard source-set edges use a
  reverse index keyed by normalized absolute output paths, ordered by
  the producer's source-set order, including shared outputs. Each source
  set's compiler outputs are read once for indexing. Scalability also
  comes from deduplicating every JAR and class directory once in
  `jar_pool` (keyed by absolute path via `internJar`, REQ-8701) and
  skipping artifact resolution for standard-source-set modules with no
  Java or Kotlin source roots, no existing unanalyzed compiler output,
  no source-bearing compile task writing a declared unanalyzed output,
  and no incoming declared project dependency. Resource roots do not
  count as language roots. Kotlin extension source and generated roots
  are discovered before deciding whether standard source sets have
  classpath readers. The init script computes the project dependency
  readers from declared configurations without resolving them, and
  recomputes the skip on every sync. These modules keep their
  `module_deps` through the resolution result's project components and
  selected variants (REQ-8702). A variant's declared outgoing artifacts
  are matched to the output index; source-set variant names and declared
  project dependencies supply edges when older Gradle releases expose
  less metadata. This path does not resolve consumer artifact views,
  task classpaths, processor paths, or detached source attachment
  configurations. Source-bearing and bytecode-bearing modules resolve
  their compile classpaths and source attachments. Parallel subproject
  resolution is avoided because Gradle's cross-project configuration
  locks serialize or fail (`"was attempted without an exclusive lock"`).
  Source sets resolve leniently via `lenientConfiguration.getArtifacts`
  and `conf.incoming.artifactView { it.lenient = true }` inside `catch`
  blocks so a single failing artifact transform or subproject does not
  forfeit the entire project's classpath, and each branch resolves
  independently, so one failing never drops what another resolved.
  Source attachments (`source_path`) resolve leniently too, so a
  dependency that doesn't resolve or ships no sources JAR leaves the
  others theirs. What resolution leaves out is reported, not dropped
  silently (REQ-1129, REQ-8661), for Java and Kotlin source sets, Kotlin
  Multiplatform compilations, Android compilations, Kotlin compiler
  plugin configurations (`kotlinCompilerPluginClasspath*`) and processor
  configurations: `annotationProcessor` and the processor configuration
  of every other source set recorded as a compilation, which also
  resolve leniently, the compile task keeping the processors that
  resolved on its processor path. A compile task's classpath, whether
  the source set's own or one the build replaced it with, is read part
  by part: configurations resolve leniently; composite and callable
  parts are unwrapped using an explicit worklist; and other parts, such
  as `main`'s output for `test`, stay. The init script looks up the
  internal filter and subtraction wrapper types at runtime and unwraps
  those types when present, applying the filter or subtraction to the
  resolved files. Each configurable file collection supplies the
  resolver for its raw paths, including paths from deferred entries.
  Nested configurable collections supply their own resolvers. The
  worklist preserves encounter order and visits shared entries once per
  resolver and result context. Filters and subtraction operands have
  distinct result contexts. A cycle is reported as an unreadable part
  and readable siblings are retained. The result distinguishes whether
  the collection was readable from whether every artifact resolved. A
  readable but incomplete configuration keeps its resolved file order. A
  selected artifact view is read through Gradle's resolution-backed
  collection and artifact visitor where available, preserving the
  selection, component coordinates, and partial results. On releases
  that lack those types, the script uses the generic file collection
  read. An optional type which exists but cannot be loaded is recorded
  against the source set that reads the classpath. A part that still
  can't be read is named as `unreadable classpath part <part>`. Kotlin
  libraries retain the resolved entries and mark the classpath
  incomplete. A Java compile task whose ordered classpath cannot be read
  records no `classpath`, so the compilation takes the module's resolved
  dependencies. An Android Java compilation whose classpath fails to
  read falls back to the selected variant's `<variant>CompileClasspath`,
  `<variant>UnitTestCompileClasspath` or
  `<variant>AndroidTestCompileClasspath` configuration, and reports the
  failure as `<source set> classpath` when that configuration is absent.
  Android unit and instrumentation test compilations name `main` as a
  friend. Kotlin compilation associations also grant friend access to
  their associated source sets. A module without source roots resolves
  and reports the compile classpaths of its source sets with existing
  unanalyzed compiler outputs or source-bearing compile tasks writing
  declared unanalyzed outputs. A module referenced by another project's
  declared dependency resolves its compile classpaths and source JARs
  even without language roots. The other source sets contribute module
  edges without pooled classpath entries. A Kotlin target, source set or
  compilation whose reading throws is reported as
  `Kotlin <target|source set|compilation|plugin options|variants> resolution`.
  Optional properties absent from a Gradle or Kotlin model are silent.
  When an existing getter or its provider throws, the script records the
  property and its cause for the reading compilation (or the module when
  the read concerns the entire Kotlin extension). The init script
  collects each module's `unresolvedModuleDependencies`, the failures of
  the lenient artifact view, classpath and processor-path files and
  directories that do not exist, exported API variant (`apiElements` /
  `jvmApiElements`) resolution failures (recorded under `exportedApi`
  and setting `exported_classpath_incomplete: true` without marking the
  producer's own `main` or `jvmMain` compilation incomplete), and the
  exceptions caught while it reads a source set's configurations,
  compile classpath, processor path and compile arguments; an exception
  already explained by another entry for the source set adds none. A
  missing file that a source set of this build writes is the unbuilt
  output of the project recorded as writing it, wherever it writes it;
  any other missing file under a build directory of a project of this
  build belongs to the project with the deepest such directory. It is
  not reported when that project is the consumer or has source roots
  other than resources. For another project without them, it is reported
  as `unbuilt output of source-less project <path>: <file>` when no
  compilation provides its declarations. A missing source-set archive
  whose owning compilation has an existing unanalyzed compiler output
  directory is represented by that compilation. A source-less project's
  source-set class directory, its source-set JAR or KLIB that packs no
  content and has no `Exec` or copy task (other than resource
  processing) as a direct dependency, and its `intermediates` when it
  applies the Android plugin, are not reported. Sync runs no packaging
  task for these archives. A missing file under an included build's
  directory, on a `build` path, is reported as that build's unbuilt
  output, because no module edge leads to it. Entries are deduplicated
  per module by dependency across Gradle APIs and source sets, and a
  configuration that fails as a whole is one entry,
  `<configuration> resolution`. The script writes one line per module,
  in project-path order, naming each entry with the source sets it
  affects and the cause
  (`module :app: 2 unresolved or skipped dependencies: org.x:y:1 (main, test: Could not find org.x:y:1.); ...`).
  The lines are the `error` of the model's `failed_builds` entry for
  `.`, marked `unresolved_only`, so the model is incomplete; `buildSrc`
  and nested builds report theirs under their own paths. A Gradle run
  that also exits non-zero or was interrupted shares that one entry,
  with the exit or interruption lines first and without the mark. A
  source set with Java or Kotlin source roots, an existing unanalyzed
  compiler output directory, or a compile task with sources writing a
  declared unanalyzed output is recorded as a compilation (REQ-9759).
  Its identity is used for exported classpaths and sibling compilation
  edges. Each such compilation records:
- Source roots, Ant excludes uniting `sourceSets.<name>.java.excludes`
  with `<compileJavaTask>.excludes` (REQ-9903), and generated-source
  directories (including the last `-s` option, scanned with javac
  option-operand grammar, and `generatedSourceOutputDirectory`).
- Per-compilation `javac` arguments assembled by `vlieJavacArgs`: builds
  on `vlieJavacBaseArgs`, which appends `-target` from
  `targetCompatibility` when no `--release` is set. Generated-root
  discovery reads the last `-s` from those base arguments without
  resolving processor artifacts. The full builder appends
  `-processorpath <asPath>` (or `-proc:none` when empty) inside
  `CompilationConfig::java_compiler_args` (rather than a separate typed
  `processor_path` field) so `vlie-workspace`, `vlie-analysis`, and
  `vlie-oracle` consume one shared `vlie_salsa::JavacOptions`
  representation (REQ-6948).
- `java_home`, the JDK whose javac the compile task runs, which the init
  script resolves inside Gradle (REQ-9985): a forked task's
  `options.forkOptions.javaHome`, else the JDK holding its
  `options.forkOptions.executable` (the directory above its `bin`), else
  its toolchain's `javaCompiler.metadata.installationPath` (Gradle 6.7
  and newer), else the JVM running Gradle (`java.home`, its parent when
  that is JDK 8's nested `jre`), which compiles an unforked task on any
  Gradle, whatever `JAVA_HOME` says. A compilation at source level 8 or
  older with no `--release` that still carries the JVM running Gradle,
  when that JVM is newer than 8 and a JDK 8 is installed, takes the
  installed JDK 8 as its `java_home` (the smallest path), because a
  platform above 8 lacks the Java EE packages JDK 11 removed, such as
  `javax.annotation`, which such a build compiles against; a compilation
  with a `--release`, a toolchain or a forked javac keeps its own home.
  The model also records `java_output` (each compilation's class output
  directory `-d` from `compileJava.destinationDirectory` (Gradle 6.1 and
  newer) or `destinationDir` (older releases), or an explicit `-d` in
  `compilerArgs` scanned with javac's option-operand grammar and
  preserving path spelling verbatim, omitted when unset and no `-d` is
  passed; Android variant and fallback `JavaCompile` tasks use the same
  rule for `main`, `test`, and `androidTest`; Maven resolves explicit
  `-d` in `compilerArgs` ahead of `maven-compiler-plugin` execution or
  plugin `<outputDirectory>` overrides and `<build>`
  `<outputDirectory>`/`<testOutputDirectory>`, persisting the effective
  directory; workspace bootstrap threads it into
  `vlie_salsa::Compilation::class_output_dir`, letting an explicit `-d`
  in `java_compiler_args` take precedence. An empty `-d` operand
  resolves to the build working directory. Without a recorded location,
  version 4 or newer Maven and Gradle models state absence, and older or
  Bazel models leave the location unknown. For a relative Bazel `-d`,
  bootstrap uses the recorded execution-root-resolved path when
  available), `other_outputs`, ordered `classpath` (REQ-9995; when
  resolving the compile task's classpath fails, for example on an
  unresolvable module or on an artifact transform that reads the
  project's unbuilt jar, the classpath is read part by part in order,
  with each configuration in it resolved leniently and every other part,
  such as a sibling source set's output, kept; a part that can be
  neither read nor taken apart leaves the compilation without an ordered
  classpath), `depends_on` (a compilation edge to a sibling whose output
  is on the compile classpath, the `--module-path` (or `-p`) or the
  `--patch-module` of its compile task, interpreting option operands
  according to the javac argument grammar, plus an edge for each
  compilation of its own project that the compilation's compile
  classpath configuration declares a dependency on, whether or not the
  resolved classpath could be read: `main` for a plain
  `project(project.path)` or one selecting `apiElements` or
  `runtimeElements`, `testFixtures` for `testFixtures(project())` or one
  selecting `testFixturesApiElements` or `testFixturesRuntimeElements`,
  the single owning compilation of a named target configuration whose
  outgoing artifacts all belong to one source set in that project, and
  none for any other named target configuration or capability, a
  category attribute other than `library`, or a usage attribute that
  isn't Java's), and `module_deps` (declared plus resolved
  `compileOnly`/transitive `api` edges). In a standard-source-set
  module, a Kotlin-only compilation that was not recorded by the
  standard source-set loop records `kmp_default_source_set` for
  non-common default target source sets and, when it has effective
  sources locally or through `kmp_depends_on` refinement, resolves its
  compile task's `libraries` and compile classpath configuration,
  prepares task-backed library producers, and records `kmp_variants`;
  compilations without effective sources skip classpath resolution
  (REQ-8702).
- Android variant compilations (`main`, `test`, `androidTest`,
  `bootClasspath`) when the Android extension is present. `test` and
  `androidTest` receive `main` in `friend_compilations` (and
  `depends_on` when `main` exists), and KMP Android host and device test
  compilations receive their `associatedCompilations` default source
  sets in `friend_compilations`.
- **Post-processing**: Syncs and merges `buildSrc` when present. Its
  model uses the same scoped reader as other Gradle models. A failed run
  that writes a valid model keeps it and records the failure under
  `buildSrc`. A run that writes no usable model preserves the outer
  modules and records the failure under the same path. Sync strips
  Gradle's `generated-sources/kotlin-dsl` accessor roots, and drops
  stray class-name operands from `java_compiler_args` for
  non-command-line compiles (REQ-6948).

The sync resolves from the repositories the build declares and from no
other, because a repository the build never named could serve another
artifact under the same coordinates. A project that resolves from
JCenter, a repository named `jcenter` or one at `jcenter.bintray.com`,
which is read-only, emits one warning through the
`SyncOptions::with_progress` sink, or `tracing` when none is attached
(written to stderr by `vlie sync` and `check-corpus`),
`Warning: <project> resolves from JCenter, which is read-only; an artifact it no longer serves stays unresolved`,
so a dependency JCenter lost reads as the build's to fix.

A protoc plugin a `GenerateProtoTask` locates by a local executable that
doesn't exist or is empty, as a plugin the build compiles from C++ is on
a host with no C++ toolchain, fails that generator; the init script
reads each task's plugins once every project is evaluated, because a
build such as grpc-java adds them in `generateProtoTasks`, which the
protobuf plugin runs in its own `afterEvaluate`, names each such task
and plugin, and when the generation run fails with one named, it runs
once more with `-PvlieSkipNativeCodegen=true` and carries that property
to `vlieProjectModel`. With `-PvlieSkipNativeCodegen=true`, the init
script removes only the missing plugins from their tasks, prunes each
dependency (task, task provider, resolved task path, or unresolved
`CharSequence` path targeting a subproject whose `projectDir`/`buildDir`
is an ancestor of a missing native executable), leaves an empty
placeholder at the missing path so declared task inputs stay satisfied,
and registers existing checked-in fallback directories
`${projectDir}/src/generated/${sourceSetOrVariant}/${pluginName}` onto
the corresponding Java or Android source set. Android admits only the
selected variant and its matching unit, instrumentation and fixture
trees alongside shared roots (REQ-9761).

An Android module's compilations are its debug `main`, unit `test`,
`androidTest`, and `testFixtures` source sets, and `main` gains existing
generated roots under the build directory
(`generated/source/buildConfig/debug`, `generated/source/aidl/debug`,
`generated/ap_generated_sources/debug/out`, and
`generated/source/proto/debug/*`) as `generated`. When
`applicationVariants`/`libraryVariants` exist (AGP 7–8), `vlieGenerate`
filters pre-compile dependencies from the debug variant's compile
providers through the shared compile-task prerequisite filter (keeping
source producers, tasks writing into Android source or generated
directories, and tasks that do not reach a compile task, and reporting
per-prerequisite resolution failures via `vlie-generator-warning:`) and
`vlieProjectModel` reads each variant's `javaCompileProvider` classpath;
when those variant collections are absent (AGP 9+), `vlieGenerate` and
`vlieProjectModel` fall back directly to `compileDebugJavaWithJavac`,
`compileDebugUnitTestJavaWithJavac`, and
`compileDebugAndroidTestJavaWithJavac` (and lenient
`debug*CompileClasspath` configurations). Java and Kotlin Android
compilations share the selected variant's boot classpath, seeded from
its Java compile task's `options.bootstrapClasspath.files`, then
`androidExt.bootClasspath`. If needed, sync looks for `android.jar` in
the platform directory matching `androidExt.compileSdk` or
`androidExt.compileSdkVersion` exactly. The SDK location comes from
`androidExt.sdkDirectory`, `sdk.dir` in the root project's
`local.properties`, `$ANDROID_HOME`, or `$ANDROID_SDK_ROOT`, in that
order. A different API level cannot satisfy the configured platform.
When the required platform is unavailable, sync reports the missing SDK
and sets `classpath_incomplete: true` on the affected compilations.

### Maven sync

`extract_with_process` (`crates/workspace/vlie-sync-maven/src/lib.rs`)
returns the build's model in memory. When `daemon = true` under
`[sync.maven]` in `.vlie.toml`, it selects `mvnd` on `PATH` when
available (REQ-9524). This explicitly overrides a project wrapper and
permits Maven Daemon to remain running between syncs. Otherwise it
locates `mvnw`/`mvnw.cmd` (`mvnw.cmd` first on Windows, `mvnw` first
elsewhere, with Windows verbatim prefixes stripped from resolved wrapper
paths) or `mvn` on `PATH`. Maven wrapper lookup applies the same
regular-file and trust boundary rules as Gradle. Every selected launcher
uses the same goals, repository fallback, and flags. The repository
fallback passes a `-Dmaven.repo.local` under the user cache when the
local repository of the settings Maven reads can't be written, unless
`MAVEN_OPTS`, `MAVEN_ARGS`, or the `maven.config` or `jvm.config` of the
nearest `.mvn` directory at or above the root sets `maven.repo.local`.
Those settings are the files that `-s` and `-gs` in that `maven.config`
name, else the user's `~/.m2/settings.xml`. Maven Daemon additionally
receives `--serial` and `--raw-streams` to preserve Maven's sequential
execution and output format. All launchers use batch mode (`-B`,
preventing Maven 3.9 from writing ANSI color codes into
`.vlie/dependencies.txt`), passing `-o` under `--offline` (REQ-9514) and
`-Dmaven.build.cache.enabled=false`. It canonicalizes the workspace root
with Windows verbatim prefixes stripped and resolves the longest
existing ancestor of each reactor module's directory and build directory
(and of `reactor_member` entries on fallback) before filtering reactor
membership and computing `/`-separated module paths, so Windows verbatim
paths, 8.3 short paths, and symlinked checkouts match uniformly. Maven
sync never runs the `install` phase. Maven writes downloaded
dependencies to `~/.m2`, and an opted-in daemon also maintains its
registry and logs. Passing `compile` with `-Dmaven.main.skip=true` lets
Maven's reactor resolve siblings to `target/classes` (which
`reactor_member` maps to `module_deps`; a module needing a sibling's
packaged or shaded JAR resolves the class directory instead):

- **Single-pass model run**: Runs `help:effective-pom`, a lifecycle
  phase chosen as below, then `dependency:tree` and
  `dependency:list -DincludeScope=test -DoutputAbsoluteArtifactFilename=true`
  with `-fn` and verification-plugin skips (`rat`, `enforcer`,
  `checkstyle`, `spotless`, `animal-sniffer`, `forbiddenapis`,
  `jacoco`). A generating run adds
  `process-test-sources -Dmaven.main.skip=true` (REQ-9511), so
  test-source generators honoring `${maven.test.skip}` execute and
  `generate-sources` runs even when `dependency:list` fails on missing
  test-jars or zips.
- **Freshness**: The run generates unless every module was built since
  its last change (REQ-9504, REQ-9523), judged before Maven starts from
  the POMs, the previous `.vlie/project.json` and file times. `--resync`
  and `--build` always generate (REQ-9506). The module set is the root
  and every `<module>` its POMs list transitively, profiles included
  (`reactor_poms`), and the previous Maven model must list that set;
  modules of nested builds in that model are not counted. A module is
  built when its `maven-compiler-plugin` `inputFiles.lst` records are
  newer than its `pom.xml`, the POM file the reactor lists for it,
  `.vlie.toml`, previous non-generated source roots, `src/`, and the
  POMs of the root and of every `pom` packaging module. It owes the
  `compile` record, and the `testCompile` record unless its previous
  source roots show neither `src/test` nor a test root on disk. A `pom`
  packaging module of a reactor owes no record. A module's build
  directory is the parent of the class output the previous model records
  for it, so an output layout elsewhere finds no record and generates. A
  single module needs no previous model: it is then judged by `target`,
  `src/` and both records. Annotation-processor compilation owes the
  same records, against the module's own POM files, `.vlie.toml` and
  source roots.
- **Incomplete previous models**: A previous model with a compilation
  marked `generated_sources_incomplete` makes the run generate. A
  reactor also generates when the model lists another module set, does
  not state complete module edges (`module_deps_complete`, so a Maven
  model that says nothing is incomplete), or has a `failed_builds` entry
  at a reactor module's path. A single module has no sibling, so it is
  still judged by the source roots and class output such a model
  records.
- **Unchanged reactors**: Where the previous model shows a module
  depending on another, the run adds `compile -Dmaven.main.skip=true`,
  because Maven resolves a sibling's classes only once its `compile`
  phase ran (REQ-9523). Otherwise it starts no phase. A source generator
  whose inputs lie outside these files is not seen to be stale.
- **Annotation-processor compilation**: `runs_processor_in_reactor`
  honors `-proc:none` overrides and triggers captured `test-compile`
  (`-pl <modules> -am` on reactors, REQ-9512) for modules that have not
  been built since last change (every module under `--resync`, which
  reuses no earlier build, REQ-8698) and carry `-processor`,
  `-processorpath`, `--processor-path`, `--processor-module-path`,
  `-proc:only`, `-proc:full`, `-A` processor options, `-Xprint`, a
  `META-INF/services/javax.annotation.processing.Processor` entry on
  their classpath, or an unbuilt sibling reactor module declaring that
  service file in its resource or source trees. Other modules are not
  compiled (REQ-9516), and `-proc:only` is avoided because test
  processors see no compiled main classes and emit false errors while
  writing `inputFiles.lst` compile records (only `proc.*` capture keys
  reach analysis in
  `crates/analysis/vlie-analysis-compilation/src/external.rs`). JDK 23+
  classpath processors without `-proc:full` still trigger a compile, and
  unrecognized custom processor flags require `vlie sync --build` (which
  forces captured `test-compile` across the entire project, REQ-9506).
  Explicit processor requests are parsed using the shared `JavacOptions`
  grammar, including attached and separate long-option values. The last
  processing mode decides whether processing is disabled. Processor
  participation is evaluated separately for main, test, and extra
  compiler executions using their own compiler settings and the
  corresponding recovered classpath. The processor compilation records
  which selected modules completed the main and test phases. A failed
  `test-compile` or `package` followed by a successful `compile`
  verifies main only. For an execution with Java inputs and an active
  processor, an unverified phase with an absent processor output
  directory marks that compilation `generated_sources_incomplete`. The
  directory is the effective execution or plugin
  `generatedSourcesDirectory` or `generatedTestSourcesDirectory`,
  defaulting to `generated-sources/annotations` or
  `generated-test-sources/test-annotations` under the build directory.
  Existing output directories, including empty ones, remain available.
  Every Maven invocation emits `Maven run: <goals>, <seconds> s` and
  `Maven build phase: ...` through the `SyncOptions::with_progress`
  sink, or `tracing` when none is attached (written to stderr by
  `vlie sync` and `check-corpus`, REQ-9515).
- **Classpath recovery in at most two runs (REQ-9518, REQ-9796)**: the
  model run runs `help:effective-pom`, the lifecycle phase the freshness
  judgement chose (`process-test-sources`, `compile`, or none), then
  `dependency:tree -Dscope=test -DoutputType=text` and
  `dependency:list`, both writing each module's `.vlie/dependencies.txt`
  (`-DappendOutput=true`, the tree first). The model run removes earlier
  effective-POM and dependency reports before invocation and aborts if
  removal fails. Only regular files supply report content. Unrecognized
  nonempty report text does not establish a dependency list or complete
  classpath. `maven-dependency-plugin` 2.x reads the `output` property
  of `help:effective-pom` as its tree's file and appends the tree to the
  effective POM. `parse_reactor` reads a document that is valid XML
  whole, requiring a `project` root or a `projects` container of direct
  project children, and otherwise the text up to where the parser finds
  text after the document's end; such a module has no tree. The tree
  resolves no archive, so a module whose list fails on an unbuilt
  reactor SNAPSHOT sibling still has its tree; no tree run or resolution
  goal (`dependency:build-classpath`, `dependency:go-offline`) is ever
  started on its own. A report splits into its tree and its list;
  recovery then runs in tiers:

1. A module whose list was written and whose POM sets no plugin-level
   `maven-dependency-plugin` filters (`classpath_report_filtered`) takes
   its list: `compile`/`provided`/`system` for `main` and all scopes for
   `test`, only archive types (a `pom`-type entry's descriptor never
   reaches the pool). When every module has such a list, no further
   dependency resolution run starts.
2. Every other module needs recovery: one with no list, or a filtered
   one, because Maven applies plugin-level `<configuration>` (such as
   `<includeArtifactIds>`) to every goal of the plugin and no
   command-line property clears it. One more lifecycle-less Maven run
   resolves all of them together, so a sync takes two runs. It resolves
   a synthetic reactor with one child per distinct coordinate,
   `dependency:list` over the children, and evaluates
   `settings.localRepository` with `help:evaluate` in the same run,
   falling back to `~/.m2/repository`. The previous synthetic reactor is
   removed before invoking Maven. If it cannot be removed, sync fails
   before Maven runs, so stale reports cannot supply a model. A module
   with a tree resolves exactly the archives its tree names (each
   dependency at the version the tree resolved, `*:*` excluded), after
   dropping non-classpath packaging types (`pom`, `war`,
   `executable-war`, `zip`, `ear`, `tar.gz`, `tgz`, `mdo`, `xml`, native
   libraries, `aar`) and mapping jar-backed types (`test-jar`, `bundle`,
   `maven-plugin`, `ejb`, `ejb-client`, `eclipse-plugin`, `osgi-bundle`,
   `hk2-jar`, `hpi`, `jpi`, `orbit`, `takari-jar`) to `.jar` (`test-jar`
   defaults to the `-tests` classifier). A module with no tree resolves
   its declared dependencies and the declared dependencies of the
   reactor siblings it depends on, transitively, one child per distinct
   coordinate and per distinct `<dependencyManagement>` and inherited
   exclusion set. Exclusions apply along each dependency path, including
   wildcard exclusions and reactor-sibling paths. A coordinate reached
   again through a different exclusion set is resolved separately, and
   the final classpath deduplicates archives. A coordinate's transitives
   resolve under the management of the module that declares it and not
   of another module of the reactor. Reactor siblings are module edges
   (their output directories, `module_deps`, compilation edges), never
   resolved as artifacts, so an unbuilt sibling never drops a module's
   transitive jars. A `pom`-type dependency contributes the dependencies
   it declares and no archive of its own, and a `provided` dependency
   contributes its resolved compile and runtime transitives with scope
   `provided`. A `system` dependency keeps its declared path.
3. The resolved files match the requested artifact extension, including
   jar-backed type equivalence, and form the module's classpath. Every
   coordinate Maven confirms unresolvable is recorded in
   `unresolved_dependencies`. A dependency the run neither resolves nor
   confirms unresolvable stays on the classpath at its expected local
   repository path, unproven. For a SNAPSHOT, the exact version archive
   wins if it exists as a regular file, otherwise the newest regular
   timestamped archive of the requested classifier is chosen by date,
   time and numeric build number. An already-written `dependencies.txt`
   list is replaced only by a classpath whose every external dependency
   the run settled; a resolve run that fails to start or proves nothing
   never overwrites it. When no module needs the resolve run's children,
   the local repository is evaluated in its own run only if a step needs
   its path, including coordinate lookup for classpath archives.
   Coordinates come from the archive path relative to the evaluated
   `settings.localRepository`, including custom repository directories.
   Both module-edge matching and annotation-processor detection use
   those coordinates. Explicit reactor main and test compiler output
   directories match their owning compilation before the generic module
   build-directory fallback, even when the output lies outside that
   build directory. A sibling test jar names its `test` compilation.
   Only when Maven cannot report the repository does coordinate lookup
   use the conventional `repository` path component. A timeout,
   cancellation, or missing JVM in any of these runs ends the sync
   (REQ-1130) without caching an unproven fallback repository.

With generation on, when a module of the reactor uses a plugin the
reactor itself builds, the modules the model run skipped run
`process-test-sources` (`-Dmaven.main.skip=true`) for their generators
in one further run before the resolve run.

- **Reactor module discovery and fallback (REQ-1138)**: `sync_maven`
  avoids `mvn help:evaluate -Dexpression=project.modules` because
  `List`-typed Help Plugin expressions hit the XStream JPMS reflection
  failure on modern JDKs. The model's modules come from
  `help:effective-pom` XML (`model_run`, active profiles only). Direct
  XML parsing of the POM files (`reactor_poms`, a narrow exception to
  REQ-1125) serves only the freshness judgements made before and after
  that run: it follows each `<module>` entry, a directory or a POM file,
  transitively, reading regular project documents under
  `<project>/<modules>` first and then each `<profile>/<modules>`,
  deduplicated, and keeps what lies under the root. Unreadable and
  non-project documents contribute no child module paths. A model run
  that reports no project fails the sync with `SyncError::MavenFailed`
  carrying Maven's error lines, or `SyncError::Download` when the run
  couldn't reach a repository, and writes no model, because roots
  guessed from `<modules>` carry no classpath Maven vouched for.
- **Partial reactor (REQ-1129, REQ-8698)**. With a usable effective POM,
  a nonzero model run or a Maven `[ERROR]` report even when `-fn` exits
  zero records the first relevant error lines at `.` in `failed_builds`.
  A module with no dependency list after all three tiers gets a failure
  at its root-relative path. An explicitly empty list is resolved. Sync
  warns once per failed path and keeps the model, including the roots of
  modules with unresolved classpaths. Maven retains the initial model
  run's evidence that each module reached dependency reporting, before
  the lifecycle-less fallback replaces its dependency lists. When
  generation is skipped or a failed model run leaves a module without
  that evidence, sync checks its declared generator outputs after all
  generation attempts. A missing output directory of an active generator
  marks its owning compilation `generated_sources_incomplete`
  independently of classpath recovery. Generated roots declared by
  build-helper and extra compiler executions are checked after model
  root assembly. Discovery resolves existing generated-root aliases to
  one canonical identity, reserves roots declared by compiler
  executions, and does not recurse through directory-link cycles. A
  missing output recovered by an unambiguous antrun copy of a unique
  untransformed internal source directory is represented by that
  directory with the copy's exclusions, so it remains complete. Existing
  output directories, including empty ones, and completed sibling
  lifecycles preserve compilation completeness. The common compilation
  dependency graph propagates missing generated declarations to
  dependent views.
- **Model construction**: Resolves `.` and `..` segments lexically in
  every source directory the effective POM names (`<sourceDirectory>`,
  `<testSourceDirectory>`, build-helper and Kotlin source directories,
  `<compileSourceRoots>` and generated-source directories), so a module
  that takes its sources from a sibling
  (`${project.basedir}/../common/src/main/java`) has a root inside the
  project. Filters modules outside the synced root, drops main/test
  roots without bound `compile`/`testCompile` executions (REQ-9760), and
  uses only goals directly declared under an execution's `goals`. A
  `<phase>none</phase>` execution contributes no compilation or
  source-root registration; declared generated-output boundaries may
  remain reserved for discovery. extracts Ant excludes by unioning
  `maven-compiler-plugin` plugin-level `<configuration>` with
  `default-compile` (`<excludes>` on main roots) and
  `default-testCompile` (`<testExcludes>` on test roots, REQ-9903),
  translates `maven-compiler-plugin` settings
  (`<target>`/`maven.compiler.target` without `<release>`,
  `<annotationProcessorPaths>` as local-repository paths,
  `<annotationProcessors>`, and `<proc>`/`maven.compiler.proc`) into
  `-target`, `-processorpath`, `-processor`, and `-proc:` in
  `java_compiler_args` (matching `plexus-compiler-javac`), and drops
  class-name operands unless `<fork>true</fork>` (REQ-6948). Adds
  `target/generated-sources` and `target/generated-test-sources`
  directories containing Java/Kotlin sources (REQ-1134, REQ-9761).
  GMavenPlus `generateStubs` and `addStubSources` contribute their
  configured or default output directory
  (`generated-sources/groovy-stubs/main`) to the main compilation.
  `generateTestStubs` and `addTestStubSources` contribute their
  configured or default output directory
  (`generated-sources/groovy-stubs/test`) to the test compilation. Blank
  output-directory settings use the next applicable configuration or
  default. Stub generation expects an output only when the configured
  `sources` or `testSources` file sets contain admitted Groovy files
  (default `src/main/groovy` or `src/test/groovy`), and test stub
  generation honors `skipTests`. The protobuf plugin's `compile` and
  `test-compile` goals contribute the corresponding Java output
  directory. Custom goals use the configured output, or the
  configured/default output base joined with `pluginId`. Missing
  protobuf outputs count only for source sets with schemas. Kotlin
  `kapt` and `test-kapt` contribute Java and Kotlin outputs under
  `generated-sources/kapt` and `generated-sources/kaptKotlin`, with
  `compile` or `test` respectively. Disabled executions and Groovy
  registration-only goals reserve their declared roots without requiring
  them to exist. Fallback discovery resolves build and declared root
  paths through symlink aliases and descends around nested declared
  roots to discover remaining generated outputs. Its boundaries include
  declared generated directories even when empty or absent, and the
  source roots of extra compiler executions. Sync marks a build-helper
  directory as generated only when it lies below the module's build
  directory, supports extra `maven-compiler-plugin` executions (for
  example, multi-release `Java21` compilations, see below), resolves
  Maven toolchains by checking `maven-compiler-plugin` `jdkToolchain` on
  the `default-compile`/`default-testCompile` execution first, then
  plugin-level `jdkToolchain`, then `maven-toolchains-plugin`'s
  `<toolchains><jdk><version>` matched against `~/.m2/toolchains.xml` by
  exact normalized version (ignoring trailing zeros) or Maven version
  range (for example, `[21,22)`, REQ-9985), pools archives in `jar_pool`
  (REQ-8701), places a module's own `main` compilation first in its
  `test` compilation's `classpath` before resolved dependencies
  (matching Maven's test classpath order, REQ-9995), and converts
  reactor sibling classpath entries into `module_deps` edges with
  `module_edges_complete`.
- **Extra compiler executions**: An extra `maven-compiler-plugin`
  execution that names `<compileSourceRoots>` becomes a compilation of
  its own. With no `<includes>` or `<excludes>` (`<testIncludes>` and
  `<testExcludes>` for `testCompile`) it compiles every file of its
  roots and takes them from the default compilations. With either, it
  records them as the compilation's `source_filter` and leaves the
  default compilations the roots they had, as Guava's `compile-java9`
  compiles only `module-info.java` of the root `main` compiles at its
  own release; a root only the execution names stays out of the default
  compilations. An extra execution owns its distinct processor output
  root and checks missing generated roots among its own source roots. A
  default compilation left with no root is dropped, its replacement
  checks the corresponding shared lifecycle generator outputs, and the
  `depends_on` and `friend_compilations` of every compilation that
  remains name only compilations of the module.
- **Compiler selection**. When no explicit Maven toolchain resolves,
  sync prefers the host if it supports the requested level. A level
  above the host selects the first configured JDK at least that new.
  Without `--release`, a source level the host has removed selects the
  first compatible entry in `~/.m2/toolchains.xml`. Entries for other
  toolchain types and entries with blank required version or JDK home
  values do not qualify. Source 5 or earlier uses `[5,9)` on hosts above
  8, source 6 uses `[6,12)` above 11, and source 7 uses `[7,20)`
  above 19. If no entry matches, `java_home` stays unset.

Ant unpack resolves a test-jar without an explicit classifier to the
Maven default `tests` classifier. Ant fileset includes and excludes
select input archives. Pattern sets select entries within each archive.
Sync writes the selected entries to a filtered JAR under
`.vlie/unpacked` through the shared atomic publication protocol
(SPC-0170). A failure while writing the replacement leaves the prior JAR
intact. Sync applies `process-classes` cleanup rules to the test view.
Unselected classes stay outside the compilation.

### Bazel sync

`vlie-sync-bazel/src/lib.rs` (`sync::bazel`, with
`vlie-sync-bazel/src/bep.rs`, `vlie-sync-bazel/src/javac.rs`,
`vlie-sync-bazel/src/actions.rs`, `vlie-sync-bazel/src/sources.rs`,
`vlie-sync-bazel/src/model.rs`, `vlie-sync-bazel/src/incremental.rs`,
and the bundled Starlark aspect `vlie-sync-bazel/src/vlie_aspect.bzl`)
imports Java, Kotlin, and Android JVM targets of a Bazel workspace into
`.vlie/project.json` in the same project model Maven and Gradle produce
(`REQ-9519`, `REQ-9520`, `REQ-9522`). Vlie does not parse `BUILD` files
directly; Bazel resolves rules, macros, generating rules, and toolchain
options and reports the resolved compiler inputs through the aspect.

- **Workspace detection and build-file hashing**: A directory holding a
  regular `MODULE.bazel`, `WORKSPACE.bazel`, or `WORKSPACE` file
  (matched case-sensitively so a `workspace/` directory or lowercase
  `workspace` file on macOS or Windows never matches `WORKSPACE`) is
  detected as a Bazel workspace (`DetectedBuildSystem::Bazel` /
  `BuildSystem::Bazel`) when no Gradle or Maven descriptor is present,
  or explicitly via `--build-system bazel` or `sync_bazel`. Build-file
  staleness hashing (`vlie-sync-inputs/src/hashes.rs`,
  `vlie-sync-inputs/src/build_inputs.rs`) tracks the Bazel files of the
  build-input table (`hashes/names.rs`) and the options files a
  `.bazelrc` imports across all packages (including under `src/`,
  `build/`, `out/`, and `target/`), and prunes `bazel-bin`, `bazel-out`,
  `bazel-testlogs`, and `bazel-genfiles` (while symlinks such as
  `bazel-<workspace>` are skipped by the non-link-following walk).
  `freshness::ROOT_DESCRIPTORS` includes `MODULE.bazel`,
  `WORKSPACE.bazel`, and `WORKSPACE` as stale-model anchors when every
  change is a removal. Bazel sync skips nested Gradle/Maven build
  discovery (`vlie-sync-core/src/nested.rs`) and clears any stale
  `.vlie/captured.json` left by an earlier Maven or Gradle sync
  (`vlie-sync-core/src/capture_policy.rs`).
- **Launcher, version selection, and offline caching**:
  `vlie-sync-bazel/src/lib.rs` locates `bazel` or `bazelisk` on `PATH`
  (returning `SyncError::NoBazel` when neither is found), queries
  `bazel info release execution_root`, requires a nonempty absolute
  execution root, and writes the bundled aspect repository
  (`REPO.bazel`, `WORKSPACE`, `BUILD.bazel`, `vlie_aspect.bzl`) through
  the shared atomic publication protocol (SPC-0170) into a stable
  content-addressed cache directory under
  `<cache_root>/bazel-aspect/<hash>/` so an `--offline` (`--nofetch`)
  sync following an online sync reuses the exact same aspect path
  without invalidating Bazel's repository cache. A write error is
  accepted when the target already contains the intended content. On
  Bazel 8+ and 9+, the aspect loads `JavaInfo` from
  `@rules_java//java/common:java_info.bzl` and runs with
  `--inject_repository=vlie_bazel_aspect=<dir>` and
  `--aspects=@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_aspect` (or
  `--override_repository` on `WORKSPACE`-only workspaces). On Bazel 7
  (and as a one-shot fallback when `--inject_repository` is
  unrecognized), the aspect uses built-in `JavaInfo` with
  `--override_repository=vlie_bazel_aspect=<dir>` and canonical
  `--aspects=@@vlie_bazel_aspect//:vlie_aspect.bzl%vlie_java_aspect`.
  Every invocation passes `--output_groups=vlie_info,vlie_artifacts`,
  `--keep_going`, `--build_event_json_file=<tmp>`, `--nofetch` when
  `--offline` is set, `--`, and the target pattern(s) (`//...` by
  default, or the configured `--bazel-target` / `[sync.bazel].targets`
  patterns).
- **Target-pattern scoping (`REQ-9521`)**:
  `vlie sync --bazel-target <PATTERN>` (repeatable, overriding
  `[sync.bazel].targets` in `.vlie.toml`) limits a Bazel import to the
  targets matching the given Bazel target pattern(s), including negative
  exclusions (for example `//services/...` and
  `-//services/legacy/...`). Every pattern is validated before Bazel
  runs via `vlie_config::sync::validate_bazel_target_pattern`, rejecting
  empty patterns, whitespace or control characters, option-like `--`
  prefixes, malformed repository prefixes, empty or dot-only package
  segments (other than a final `...` wildcard), trailing slashes,
  multiple colons, empty target names, misplaced `...` wildcards (or
  non-wildcard target names after `...`), `*` or `\` in package names,
  and disallowed target-name paths with an error naming the invalid
  pattern (`InvalidSetting::InvalidBazelTarget`,
  `SyncError::InvalidBazelTarget`, or a CLI usage error). When target
  patterns are configured, `vlie-sync-bazel/src/lib.rs` runs the
  non-propagating `vlie_java_scoped_aspect` (`attr_aspects = []`)
  instead of the workspace-wide `vlie_java_aspect`, so only matched
  targets emit `.vlie-target.json` and become workspace modules while
  their own `vlie_artifacts` still materialize compile-classpath jars of
  unmatched or excluded workspace dependencies (which `model.rs` interns
  into `jar_pool` as `ClasspathItem::Archive` entries). If Bazel itself
  rejects a pattern and produces no targets,
  `vlie-sync-bazel/src/lib.rs` returns `SyncError::BazelFailed` with
  Bazel's `ERROR:` lines, prepending the complete requested pattern list
  whenever any requested pattern is absent from Bazel's stderr.
- **Incremental extraction**: the shared CLI and language-server sync
  caches resolved aspect targets and compiler actions in
  `.vlie/bazel-targets.json`. The cache records the workspace, execution
  root, Bazel major version, aspect version, model feature level,
  effective settings, offline mode, environment digest, and build-file
  digests. It is eligible only when its digests match a complete
  published Bazel model with a current feature level and the cache
  identity matches. For changed `BUILD` and `BUILD.bazel` files, Bazel's
  `rbuildfiles` query identifies the defining packages, including
  symlinked BUILD files. For changed `.bzl` files, it identifies
  packages that load them transitively. A reverse-dependency query
  (`rdeps`) selects affected rules within the import scope. Impact
  queries submit their arguments, environment and working directory as
  requests through `ProcessRunner`. The non-propagating aspect and the
  compiler-action query run for those targets. An empty affected set
  needs no aspect run. The extractor replaces affected target metadata,
  removes obsolete targets in affected packages, and reconstructs the
  model and jar index from the merged set. Explicit `--resync`,
  unchanged build files, added or removed BUILD files, removed macro
  files, other changed build inputs, incompatible caches, unsuccessful
  impact queries, and macros whose loading packages cannot be
  established use full extraction. Manual-tagged targets that can affect
  import membership also require full extraction because Bazel query and
  build expand wildcard patterns differently. Scoped imports also use
  full extraction when aliases or test suites can expand the selected
  rules, or cached targets fall outside the directly matched scope.
  Changed toolchain or runtime rules in the unconfigured impact graph
  require full extraction because loading-phase queries cannot establish
  configured toolchain consumers. A partial incremental result triggers
  full extraction. Generated sources remain staged until the extractor
  accepts the model; a rejected incremental attempt leaves the previous
  generated-source tree intact. The existing sync lock and build-file
  snapshot check govern model publication.
- **Aspect metadata**: `vlie_java_aspect` propagates a private provider
  along `deps`, `exports`, `runtime_deps`, and Kotlin `associates`
  inside the main repository (skipping external repositories and import
  rules) so `manual` dependencies and targets behind `exports`-only
  facades remain included in `vlie_info` and `vlie_artifacts`. For each
  main-repository target providing `JavaInfo` with Java sources or
  generated sources/srcjars (including generating rules whose `JavaInfo`
  has `compilation_info` set to `None`, such as `java_proto_library`,
  which are extracted from non-source
  `java_outputs.source_jars`/`source_jar` or `JavaInfo.source_jars` with
  `transitive_compile_time_jars` as their classpath), `vlie_java_aspect`
  writes `<name>.vlie-target.json` to `vlie_info` and requests generated
  `.java` files, `.srcjar` archives, `compilation_classpath`,
  `boot_classpath`, and `annotation_processing.processor_classpath` jars
  in `vlie_artifacts`. Class jars are requested for Kotlin and Android
  rules and for targets without `compilation_info`.
  `compilation_info.javac_options` is reversed from Bazel's preorder
  depset and shell-tokenized (matching `rules_java`'s
  `tokenize_javacopts`), and `java_home` is read from the target runtime
  toolchain (`@bazel_tools//tools/jdk:runtime_toolchain_type`, falling
  back to `@bazel_tools//tools/jdk:toolchain_type`).
- **Kotlin JVM compilation actions**: the aspect enumerates JVM targets
  and requests compiler artifacts, including generated source archives.
  Build uses `--remote_download_outputs=all` so compiler-action inputs
  are materialized locally even with remote caching. Sync queries
  configured actions with
  `bazel aquery 'mnemonic("KotlinCompile|KotlinKapt|KotlinKsp|KotlinKsp2|Javac", deps(//...))'`,
  `--output=jsonproto --include_param_files --include_artifacts=false --keep_going`
  and `--nofetch` for offline sync. It prefers target configurations
  over tool configurations unless a reported configured output root
  specifically matches a tool configuration. Kotlin actions identify
  Kotlin targets, carry toolchain and plugin options, and describe
  source and classpath inputs. KAPT and KSP actions contribute processor
  names and classpaths. KSP2 provider names are read from their service
  descriptors on the processor classpath. Kotlin associates map their
  friend jars to module-qualified compilation references. A failed query
  retains aspect metadata and records a failed build, with missing
  Kotlin actions marked incomplete. Network failures use the usual sync
  network-error classification.
- **Android JVM compilations (`REQ-9522`)**: Android libraries and
  binaries use the ordinary JVM model, and their resolved compiler
  actions supply what merged providers leave out. In a scoped query,
  Android targets widen the scope to their dependency graph, which
  reaches configurations behind platform transitions. A target reads the
  actions that write under its configured output root. A Javac action
  that compiles its declared or KAPT-generated sources is preferred;
  another Javac action of an Android target, such as resource
  compilation, leaves its jar an archive. Each label's model uses one
  complete configured target when available, while dependency edges can
  resolve its other built configurations. Android boot jars precede
  other classpath entries of the Java compilation, as in Gradle, and the
  Kotlin compilation takes the platform from its action's classpath.
  KAPT's stub jar maps to the target's compilation and its class jar
  remains an archive. A target without a compiler action for its
  sources, including KAPT-generated Java with no Javac action, has both
  its classpath and its generated sources marked incomplete, as has
  every Android target after a failed query.
- **BEP discovery and model construction**: `vlie-sync-bazel/src/bep.rs`
  parses the Build Event Protocol NDJSON file to collect
  `.vlie-target.json` paths (from percent-encoded `file://` URIs or
  `pathPrefix` + `name` relative to `execution_root`) and any failed
  `targetCompleted` labels. A malformed or nonlocal URI, including a
  decoded NUL, uses the `pathPrefix` and `name` fallback.
  `BazelArtifactSource` supplies model artifact presence, source copies
  and streaming archive reads. The staging guard owns publication and
  removes staged outputs when extraction fails.
  `vlie-sync-bazel/src/model.rs` (with `javac.rs` and `sources.rs`)
  turns each target into a `ModuleConfig` with `build_system: "bazel"`
  and `module_edges_complete: true`: hand-written in-workspace sources
  are grouped into workspace-relative source roots scoped by
  `CompilationConfig::source_filter` so targets sharing a package
  compile only their own sources; generated `.java` and `.kt` files,
  `.srcjar` entries (validated against path traversal), and
  external-repository sources (mapping leading `../<repo>/...` under
  `_external/<repo>/...`) are staged into a sibling directory and
  atomically swapped into `.vlie/bazel-gen/<target-dir>/` as
  `generated: true` source roots only after every target builds cleanly;
  tokenized `javac_options` populate `java_release`, `java_source`,
  `java_target`, `java_output` (only when `-d` is explicitly passed,
  resolved against the execution root, with an empty operand naming that
  root), `java_compiler_args` (including `-processor`, `-processorpath`,
  and `-bootclasspath` when applicable), and `annotation_processors`. An
  explicit processor module path prevents insertion of a synthesized
  ordinary processor path. Kotlin compiler options populate
  `kotlin_compiler_args`, `kotlin_api_version`, and
  `kotlin_language_version`. A mixed target has a Kotlin compilation
  (`main` or `test`) and a Java compilation (`mainJava` or `testJava`)
  with mutual dependency edges. Each owns its own language's files and
  uses its compiler's options and classpath. The same directory may have
  one source root per language. Source filters exclude the other
  language, including in generated archives. Workspace target jars map
  to `ClasspathItem::Compilation` and `ModuleDepConfig` while external
  jars are interned into `jar_pool` in exact Bazel classpath order.
  Under `--keep_going`, targets with missing generated files, missing
  jars, or failed dependencies are marked `generated_sources_incomplete`
  / `classpath_incomplete` alongside a `failed_builds` entry so
  `incomplete_compilations()` suppresses false unresolved-name errors;
  total failure returns `SyncError::BazelFailed` with Bazel's `ERROR:`
  lines.

### Nested builds

`nested::merge_nested_builds`
(`crates/workspace/vlie-sync-core/src/nested.rs`) detects nested builds
mechanically (avoiding per-project user configuration), resolves the
outer root, nested build directories, referenced build outputs, and
absolute outer source roots via longest existing ancestors with Windows
verbatim prefixes stripped, and recursively extracts and merges them in
memory (`build_nested_model`) after the outer build's model is extracted
rather than leaving them to the catch-all (which produces false
positives from missing classpaths) or excluding them from the workspace
(which breaks cross-references and REQ-8723; REQ-9762). The nested
builds are chosen and merged as follows:

- Includes Gradle `includeBuild` targets reported by the init script
  (handling Gradle sibling builds). Each is a Gradle build, also without
  a settings file of its own. An included build is found once however
  its path is spelled, and a path that leads back to the root names
  none. Candidate module and nested-build directories use canonical
  identity, including symbolic-link aliases, before deduplication and
  mounting. Parent segments following a link resolve from its target.
  The discovery spelling is retained to report a refusal of an alias to
  an outside target. UNC paths accept both separator spellings and
  normalize parent segments within the server and share boundary. A
  complete server/share prefix identifies the share; repeated POSIX root
  separators normalize to the POSIX root. Windows verbatim prefixes are
  stripped before normalization.
- Includes builds of a different tool than the outer build in any outer
  module directory or one level below the root. A `pom.xml` in the
  directory of a module the outer Gradle build itself builds, one with a
  build script of its own or with source roots, makes no nested Maven
  build, as in a project either tool can build.
- `nested_builds` decides the tool of each nested build from its own
  files, and `build_nested_model` syncs it with that tool.
  `--build-system` names the tool of the outermost build alone.
- Builds that include each other are each synced and merged once: a
  build that includes one whose sync is under way merges nothing for it.
- Includes standalone Maven reactor roots one level below a Maven
  project root (such as Guava's `android/`, REQ-9901) guarded by four
  checks in `nested_build_roots` / `is_maven_reactor_root`: requiring
  `<modules>` or Maven 4 `<subprojects>` excludes standalone
  single-module sample or fixture POMs beside the reactor; requiring no
  `<parent>` distinguishes an independent `mvn` reactor root from a
  submodule owned by another reactor; verifying no outer module lies at
  or under the directory avoids re-syncing a reactor already listed by
  the outer build; and limiting depth to one level below the root keeps
  deeper test-fixture reactors (such as under `src/test/resources`) out.
  Such a reactor holds no outer module and no outer build file names it,
  but it is code in the trusted repository: it inherits the outer root's
  trust unless it has or lies in a VCS root of its own; without
  inherited trust or a grant of its own, its Maven never starts and it
  is recorded in `failed_builds` with the refusal (REQ-0756, REQ-0758).
- Excludes unlisted same-kind builds and deeper test-fixture build files
  (REQ-9760).
- A nested build runs under the outer sync's `.vlie/sync.lock` and its
  own root's `.vlie/sync.lock`, which the outer sync takes after the
  nested trust check and holds until it has published, so a direct sync
  of the nested root and the outer sync never read or remove each
  other's raw model. A nested build writes no `.vlie/project.json` of
  its own; only the outermost sync publishes, once, with every nested
  build merged. A nested Gradle build's `.vlie/sync-output.json` and the
  nested root's `.vlie/sync-run.json` stay in its directory until that
  publish, which removes both.
- When a nested Gradle build's scripts read an outer Maven module's
  packaged JAR that isn't built yet, `maven::package_modules` packages
  those modules with the outer build's Maven first, under the outer
  build's options and trust.
- `merge_build` prefixes nested module IDs with `:<rel>`, rebases
  relative paths, resolves `..` and `.` segments lexically in both paths
  and module IDs, so a build has one path and one module ID however it
  was reached: a build `a` includes as `../b` is merged into `a` under
  the ID `:..:b` and path `../b`, and merging `a` into the outer build
  resolves them to `:b` and `b`. A `..` that climbs above the merging
  build's root stays for the build that includes it to resolve, so only
  the outermost build's model decides that a path leaves the project.
  Mounts on different drives or shares retain absolute paths for final
  confinement. A nested module without a directory inherits the mount
  directory as its boundary. Before the outermost model is published,
  `confine_to_root` drops each module, source root, module dependency,
  and classpath reference that still climbs above the project root, and
  each module and source root at an absolute path outside it, and sync
  reports what it drops with a warning naming the module and path. A
  path that starts with `/`, `\` or a drive is absolute on every system.
  A classpath reference to a module that no build supplies is dropped as
  well, with a warning, and marks that classpath incomplete, as is one
  to a compilation of a replaced module that the nested module of the
  same ID doesn't have. A friend that names no compilation of the model
  is dropped. A `failed_builds` entry stays even when its path climbs
  above the root, as the record of a build that didn't sync (REQ-7067).
  A nested module whose ID an outer module with the same path already
  holds merges once; one whose ID a module at another path holds is left
  out with a warning. `merge_build` adds each archive of the nested
  `jar_pool` to the outer one once, by path and ID, and renumbers the
  references to it, and combines `module_edges_complete`. It replaces an
  outer module under `<rel>` that the nested build models as well: one
  in the directory of a nested module, or one whose source roots,
  resources aside, the nested build all compiles. An outer module under
  `<rel>` that the nested build doesn't model stays, as a Gradle module
  inside a Maven reactor's directory does. A build that failed is in
  `failed_builds` once with the same error, however many builds include
  it. Failed nested syncs preserve the outer model, mark outer
  compilations whose module directory or source roots lie inside the
  failed nested build `classpath_incomplete: true`, and append a
  `FailedBuild` entry to `failed_builds` recording the build's
  root-relative `path` (rebased across recursive nested merges) and the
  first 20 lines of the build tool's error (REQ-7067). Absolute source
  roots inside the outer workspace are compared relative to that
  workspace. External absolute paths cannot match a nested build's
  relative path.
- When the outer build owns all roots of a nested compilation and both
  views match in classpath, `javac` options, JDK, target platform, and
  model completeness (`incomplete_compilations`), and for Kotlin roots
  also in `kotlinc` arguments, Kotlin versions and compiler plugins, the
  merge redirects an ordinary dependency on it to the outer
  compilation's classpath entry; any difference keeps the nested
  compilation as a view of its own (REQ-9906), and so does a dependency
  or refinement edge to another compilation. A directory declared as a
  root of two languages goes to the outer build only when it owns both.
  A borrowed root adds a module dependency for each scope that reads it.
  A friend edge to a removed sibling becomes a
  `friend_module_compilations` edge to each outer owner. A source set
  that another one refines keeps its roots, because a refinement edge
  names only a source set of its own module. Edges to surviving siblings
  stay, including those to source sets declared without roots. A
  compilation that takes its dependencies by scope gets module edges
  alone, so its archives stay visible.
- A nested Maven module declares its own POM's dependencies and those of
  the local parents it inherits. A POM at `relativePath` is the parent
  only when no coordinate `<parent>` states differs from its own, and an
  empty `relativePath` names none on disk. A dependency the module
  declares replaces the inherited one with the same group, artifact,
  type and classifier, so a module can narrow its scope.
- When an outer Gradle build encloses a nested Maven build,
  `wire_nested_maven_to_outer_gradle`
  (`crates/workspace/vlie-sync-core/src/nested/wire.rs`) wires direct
  and Maven-reactor-sibling-transitive unresolved snapshot dependencies
  (reconciling POM and model sibling edges so optional, excluded,
  `test`, and `provided` transitive edges never leak) whose coordinates
  match a single outer Gradle module to that module's consumer-visible
  JVM API variant (`exported_classpath` populated by Gradle sync from
  `Usage.JAVA_API` for standard JVM modules and from `jvmMain` /
  `jvmApiElements` with `TargetJvmEnvironment.STANDARD_JVM` for Kotlin
  Multiplatform producers). Direct matches replace absent retained
  archives in-place or insert in Maven POM order, and transitive matches
  stay anchored immediately after their introducing reactor sibling
  (`REQ-9759`, `REQ-9995`). Unwired coordinates — including artifact
  names shared by multiple outer Gradle modules, outer producers without
  a JVM compilation, producers whose `exported_classpath_incomplete` is
  set, and unmatched transitive unresolved coordinates inherited from
  reactor siblings — stay recorded in `unresolved_dependencies`, emit
  sync warnings, and keep affected compilations marked
  `classpath_incomplete: true` (`REQ-8661`).

### Compilations, classpath scoping, and module placement

- **Compilations**: Each synced module lists explicit `compilations`, or
  `effective_compilations` derives `main` and `test` (omitting empty
  ones). `vlie-workspace` creates primary and `Vfs::add_view` secondary
  views so files belonging to multiple compilations are analyzed against
  each compilation's classpath and options (REQ-9906). The shared
  `vlie-ide-diagnostic-reports` reporting path merges identical
  diagnostics across views and labels view-specific ones for CLI and
  LSP.
- **Test sources**: A source file belongs to tests when its compilation
  compiles tests. `CompilationConfig::compiles_tests` marks compilations
  named `test`, names ending in `Test` (such as `jvmTest`), and any
  compilation with the `test` scope. Derived and convention models mark
  the test compilation from their test source roots. Bazel test targets
  use a test compilation. Bootstrap records these compilation IDs in
  `FileCompilations::tests`. `vlie_analysis::is_test_source(db, file)`
  reads the file's compilation and its marking through the shared
  `vlie_salsa::is_test_source` predicate. A file with no known
  compilation counts as production source. Membership is per compilation
  view and independent of file paths and root generation.
- `ProjectConfig::descriptor_of` treats an absent, empty, or `.` module
  path as the workspace root and removes leading `./` components.
  `vlie check` reports the selected build file relative to the workspace
  root.
- **Exclude matching (REQ-9903)**:
  `vlie_sync_dispatch::sync::excluded_by`
  (`SourceRootConfig::excludes_path`) owns the Ant-style exclude
  dialect: `**` matches any number of directories, `*` and `?` match
  within one path segment, a trailing `/` matches everything under that
  directory, and a bare pattern with no `/` matches only at the top of
  the root (`module-info.java` does not match `a/module-info.java`). A
  compilation's `source_filter` (`SourceFilter::admits`) selects the
  files it compiles under its roots in place of the roots' `excludes`: a
  file must match one of `includes` when there are any, and no
  `excludes` pattern. Excluded files are not claimed by the module root
  during bootstrap and fall through to the catch-all (outside the
  default build, REQ-9760); a file one compilation's root excludes and
  another's `source_filter` includes belongs to the second.
- **Classpath scoping and resolution order (REQ-7912, REQ-7913,
  REQ-7930, REQ-7931, REQ-7932)**: Workspace types are scoped via
  `ModuleAssignments` and `FileCompilations` (REQ-1135). Each
  compilation's `ClassView` ranks `--patch-module` archives first
  (REQ-7932), then its own platform archive (`Compilation::platform` for
  Java files and `Compilation::kotlin_platform` for Kotlin files when
  set, REQ-7931), then `--module-path` archives (REQ-7930), then ordered
  `classpath` archives (REQ-9995) and unanalyzed `other_outputs`
  (REQ-9993). Whenever a compilation records a classpath
  (`archives: Some(_)`), every unlisted pool archive is hidden
  (REQ-5870); only a compilation with no recorded classpath
  (`archives: None`) falls back to unhidden pool entries.
- **Mixed-language and non-analyzed compiler outputs**: `other_outputs`
  records directories from compilers other than `javac` (REQ-9991).
  Reading `kotlinc` or `kapt` class directories into Vlie's classpath
  would duplicate declarations already analyzed from Kotlin source,
  whereas non-parsed languages (`ajc`, `groovyc`, `scalac`) have
  bytecode as their only declarations: directories from `javac`,
  `kotlinc`, and `kapt` are analyzed from source
  (`analyzed_from_source == true`), while outputs from other compilers
  are added as bytecode archives (REQ-9993). Gradle reads the source
  set's class directories independently of the Java compile task's
  destination. If that destination cannot be read, the conventional Java
  class directory is excluded by its parent directory name. It maps the
  non-`compileJava` directories by name (`kotlin` -> `kotlinc`,
  `aspectj` -> `ajc`, `groovy` -> `groovyc`, `scala` -> `scalac`,
  `tmp/kapt3/` -> `kapt`, else parent directory name). A Gradle source
  set with no Java or Kotlin roots and an existing unanalyzed output, or
  a source-bearing compile task writing a declared unanalyzed output,
  retains its compilation with empty `source_roots`, its
  `other_outputs`, its scoped classpath and its API export identity. The
  compile task is identified from the class-directory writers, including
  direct dependencies of the source set's classes lifecycle task on
  Gradle releases that expose that task as the writer. When generation
  fails before the compiler writes its output, its compilation carries
  `generated_sources_incomplete`, which propagates to consumers through
  the compilation edges. Consumers of its directories or source-set
  archive read the same bytecode through their compilation edge,
  including Java and Kotlin consumers and same-module test compilations.
  An absent output alone does not create an empty compilation. Maven
  records a Kotlin module's output directory as `kotlinc`. For
  Java-to-Kotlin source interop, `vlie-declaration-index` projects
  Kotlin files (`jvm_projection` and `source_facade_classes`) so Java
  sees Kotlin classes and file facades (`FooKt`,
  `@file:JvmMultifileClass`) directly from source (REQ-9763).
- **Module placement (REQ-6782)**: `ModuleConfig::java_module` records
  `SourcePath { name }` or `Patch { name }` placements, propagated by
  bootstrap into `ModulePlacements` for the JPMS module graph
  (SPC-1460). Gradle and Maven sync leave `java_module` unset (`None`);
  `vlie-oracle` sets `ModuleConfig::java_module` (`SourcePath`) only for
  `modulesourcepath` tests, passes `--patch-module` and
  `--module-source-path` in `java_compiler_args` across generated
  modules instead of setting explicit `Patch` placement, and writes
  `PROJECT_CONFIG_VERSION` (v4) because v1 downgrades `java_release` to
  `-source` and leaves `ct.sym` unread.
- **Default build and working set**: With a synced model, files not
  claimed by any synced module enter `DefaultBuild`'s unbuilt set so
  `all_diagnostics` drops `Error`-level diagnostics for them while
  keeping them navigable (REQ-9760). `ProjectConfig::in_working_set`
  supports exact module IDs and `*` globs for working-set scoping
  (REQ-9907). Workspace bootstrap captures each root's `WorkingSet`
  (active patterns and matched module IDs) from the validated model in
  `resolve_modules` and carries it as owned data through `WorkspaceScan`
  and `BootstrapReport` (on both ordinary scans and fast sibling
  attaches), alongside `RootModules` (`BootstrapReport::file_modules`)
  recording each indexed file's root-local module ownership or explicit
  unclaimed catch-all status. `WorkingSet` distinguishes unrestricted
  roots (no model or empty `working_set`) from a nonempty pattern list
  that matches no module; when restricted, unclaimed catch-all sources
  outside any named module are excluded.

### Integration with Salsa and availability levels

`ProjectConfig` is a plain `serde` model owned by `vlie-project-model`
and re-exported by `vlie-sync-dispatch`. During bootstrap
(`vlie-workspace`, SPC-0150), `ProjectConfig` is projected into Salsa
inputs: `Workspace`, `ModuleAssignments`, `FileCompilations`,
`LanguageVersions`, `CompilerOptions`, `ClasspathInput`, `DefaultBuild`,
`ModulePlacements`, `SourcePaths`, and `ExternalDiagnostics`.

- **Single-parse compiler options**: `ProjectConfig` stores `javac`
  options solely in `java_compiler_args` (with no redundant typed fields
  such as `module_path` or `add_modules`). Bootstrap parses
  `java_compiler_args` once into `vlie_salsa::JavacOptions` inside
  `CompilerOptions` (`by_module` / `by_compilation`), so every check
  shares one grammar of `javac` options and edits to one module's
  options invalidate only its dependents.
- **Build descriptors**: `ProjectConfig` and `ModuleConfig`
  intentionally carry no `descriptor` field; workspace bootstrap derives
  each module's build descriptor (`pom.xml`, Gradle build file, or
  `.vlie/project.json`) from `build_system` and module `path` and stores
  it in `CompilerOptions::descriptors`.

| Availability      | Project requirement                                                                 |
| ----------------- | ----------------------------------------------------------------------------------- |
| `Lexical`         | None                                                                                |
| `OpenFilesParsed` | Open files parsed (no project model required)                                       |
| `FullyParsed`     | Source files discovered from synced, convention, or catch-all roots                 |
| `FullSemantic`    | JDK, Kotlin stdlib, and resolved dependency archives registered in `ClasspathInput` |

## Failure paths

`vlie sync` exits with status `2` on an error that leaves no usable
model, prints the error message and writes no model (REQ-1128); partial
Gradle or Maven module failures warn and write the successful modules
when a model is produced, recorded as incomplete (REQ-1129, REQ-8698).
Build-tool requests go through `tool::run_request` and a process runner.
The disk-backed `TimedProcessRunner` in
`crates/workspace/vlie-sync-core/src/tool.rs` drains the output on its
own threads and polls the process against the sync timeout.

| Failure                               | Behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No Maven, Gradle, or Bazel build      | Returns `SyncError::NoBuild` (`no Maven, Gradle, or Bazel build found`), which says to run Vlie on the directory that holds the build files, and writes no model (REQ-8704).                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Wrapper / tool missing                | Returns `SyncError::NoGradle`, which says to run `gradle wrapper` in the project to add a wrapper or to install Gradle, `SyncError::NoMaven`, which says to install Maven and put `mvn` on `PATH` or to add the Maven wrapper, or `SyncError::NoBazel`, which says to install Bazel or Bazelisk and put `bazel` or `bazelisk` on `PATH` (REQ-1141).                                                                                                                                                                                                                                                                                       |
| Wrapper not executable (Unix)         | `tool::ensure_executable` sets the wrapper's executable bit wherever it is readable, warns that it did, and the sync runs it (REQ-1139); a wrapper whose mode can't be read or set fails with `SyncError::WrapperNotExecutable`, naming the path, the reason and `chmod +x`.                                                                                                                                                                                                                                                                                                                                                              |
| Build tool exceeds its timeout        | The timed process runner kills the tool and waits for it; `tool::run_request` returns `SyncError::Timeout` (`Gradle did not finish within N s and was killed`, likewise for Maven and Bazel); the sync ends and writes no model, whether the tool ran the root build or a nested one (REQ-1130).                                                                                                                                                                                                                                                                                                                                          |
| No JVM                                | A launcher that fails reporting no Java (`JAVA_HOME is not set and no 'java' command could be found`, `JAVA_HOME is set to an invalid directory`, `JAVA_HOME environment variable is not defined correctly`, `JAVA_HOME is not defined correctly`, `JAVA_HOME not found in your environment`, `Unable to locate a Java Runtime`, `No Java runtime present`) returns `SyncError::NoJvm` (`JVM not found. Install JDK 17+ or set JAVA_HOME`); the sync ends and writes no model, whether the launcher ran the root build or a nested one (REQ-1131).                                                                                        |
| Download failure                      | A failed run whose output reports a download failure (among them an offline-mode resolution miss, including Maven's unresolved goal prefix under `--offline`) returns `SyncError::Download` with its kind, host, settings file, and line. An unreachable host or an offline cache miss suggests `vlie sync --offline` or building the project once, or under `--offline` building it once online; a run that still produced a model warns with the same text (REQ-1140).                                                                                                                                                                  |
| Build script / tool error             | Gradle returns `SyncError::GradleFailed`, Maven `SyncError::MavenFailed`, and Bazel `SyncError::BazelFailed`, each with the first relevant lines of the tool's output, at most 20 (`tool::ERROR_LINES`): Gradle's `* Where:` and `* What went wrong:` blocks up to `* Try:`, `* Exception is:` or `BUILD FAILED`; Maven's `[ERROR]` lines without their help links and boilerplate; Bazel's `ERROR:` and `FATAL:` lines; else the first non-empty lines (REQ-1142). The same lines fill the `failed_builds` entry of a failed run; the lines naming unresolved Gradle dependencies are Vlie's own, one per module, and are not truncated. |
| Partial module / nested-build failure | Gradle lenient resolution and Maven `-fn` keep successful modules; a Gradle run that fails after writing its model keeps it with a `failed_builds` entry for `.`; dependencies Gradle's lenient resolution leaves out are named, one line per module, in that same entry; failed nested builds warn and append to `failed_builds` (REQ-1129, REQ-7067).                                                                                                                                                                                                                                                                                   |
| Interrupted earlier run               | Gradle recovers a valid `.vlie/sync-output.json` with a decodable generation sidecar when present as an incomplete model; a malformed or invalid model or malformed sidecar is discarded and Gradle runs. `--resync` discards both (REQ-8698).                                                                                                                                                                                                                                                                                                                                                                                            |
| Built model breaks a rule             | The sync fails with `SyncError::InvalidModel` naming the rule, the module, and the value that breaks it, writes no `.vlie/project.json`, and removes the attempt's raw models (REQ-1127).                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Invalid or newer `project.json`       | `load_project_config` returns `ProjectConfigError` for a model that can't be read, parsed or validated, and loads a newer schema's known fields (REQ-1127).                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Missing dependency JAR                | `resolve_classpath` leaves the archive out and returns it in `unresolved`, and the caller warns `JAR not found: <path>` (REQ-8661).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
