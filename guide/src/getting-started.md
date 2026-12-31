# Getting started

This page installs Vlie, syncs a Maven, Gradle, or Bazel project, checks
it, and opens it in an editor.
[Supported platforms and versions](supported-platforms.md) lists what it
needs.

## Install

Install the server, which is the `vlie` command and `vlied`, the engine
it runs. Keep the two from one build in the same directory: without its
`vlied`, `vlie` answers only `--help` and `version`, and reports a
broken installation otherwise. For Visual Studio Code alone, the
[VSIX](editors/vscode.md) already holds both.

### Server archive

On Linux or macOS, the installer puts both in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh
```

On Windows, in PowerShell 7 or later:

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1 | Invoke-Expression
```

The installer scripts are also available as assets on each release page.
Both check the archive checksum and verify its build attestation when
authenticated GitHub CLI 2.68 or later is available. If attestation
verification is unavailable, they report that only the checksum was
verified; a failed attestation rejects the installation.

- Default directory: `~/.local/bin` on Unix,
  `%LOCALAPPDATA%\Programs\vlie` on Windows. Add it to your `PATH`.
- Use `--dir` to choose another directory and `--version` to pin a
  release, including a deliberate downgrade.
- Without `--version`, the installer selects the newest release, never a
  [nightly build](#nightly-builds).
- Both binaries are staged before replacing the installed pair, and a
  failed engine replacement restores the client.
- On Windows, the engine cannot be replaced while a background `vlied`
  runs from it. Before upgrading, close your editors and wait for
  `vlied` to exit (by default ten minutes after its last client), or run
  `vlie daemon stop`.

Alternatively, download the archive for your platform from
[GitHub Releases](https://github.com/vlie-dev/vlie/releases), extract
it, and keep `vlie` and `vlied` together in one directory (both names
end in `.exe` on Windows). Then check the installation:

```console verified
$ vlie version
vlie ...
```

### Nightly builds

A nightly build holds the newest state of the `main` branch, before it
is released.
[GitHub Releases](https://github.com/vlie-dev/vlie/releases) keeps the
last seven as pre-releases named `nightly-YYYYMMDD`. Install the newest
one on Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh -s -- --channel nightly
```

On Windows, in PowerShell 7 or later:

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1))) -Channel nightly
```

To go back to an earlier nightly build, name it with
`--version nightly-YYYYMMDD` instead of `--channel nightly`. To return
to a release, name its version, such as `--version 0.1.0`: the installer
refuses to replace a newer version with an older one unless you name it.

The installer checks a nightly archive as it checks a release: its
checksum, and its attestation when GitHub CLI is available. Vlie's
[release notices](#release-notices-and-privacy) never announce a nightly
build.

### Verify a downloaded release

Releases with attestations list the verification command in their notes
(requires GitHub CLI 2.68 or later):

```sh
gh attestation verify <asset> --repo vlie-dev/vlie
```

On macOS, verify a download from a checkout of this repository with a
Rust toolchain (or a prebuilt `xtask` binary in `VLIE_XTASK`):

```sh
tools/verify-macos-release.sh <dir> <version> <platform>
```

It checks the archive checksum and both build IDs, verifies both
Developer ID signatures and Apple notarization, and runs the Java and
Kotlin CLI and LSP smoke test. Release notes record the result for Intel
and Apple Silicon and identify unsigned binaries.

On Windows, release notes list each platform as `signed` or `unsigned`.
For a `signed` `win32` archive, download its `.sha256` file beside it
and run verification with the signer named in the notes
(`Windows signer`):

```powershell
./tools/verify-windows-release.ps1 -Archive vlie-<version>-win32-x64.zip -Subject '<signer>'
```

It fails unless the checksum matches and both executables have valid
Authenticode signatures, trusted timestamps, and the expected signer.

### Linux packages

On Debian, Ubuntu, Fedora, and RHEL with glibc 2.35 or later, each
release also has a `.deb` and an `.rpm` for x64 and arm64. Download the
one for your system from
[GitHub Releases](https://github.com/vlie-dev/vlie/releases) and install
it, which puts `vlie` and `vlied` in `/usr/bin`:

```sh
sudo apt install ./vlie-<version>-linux-x64.deb
sudo dnf install ./vlie-<version>-linux-x64.rpm
```

No apt or dnf repository serves these packages: to upgrade, install the
newer release's package the same way. Remove it with
`sudo apt remove vlie` or `sudo dnf remove vlie`. A system with an older
glibc, such as RHEL 9 with 2.34, refuses the package: extract the
release's `linux-<arch>-musl` [server archive](#server-archive) there
instead.

### From source with Cargo

With Rust 1.100.1 or later (the `rust-version` declared in
`Cargo.toml`), install or upgrade both `vlie` and `vlied` from a release
tag in one command:

```sh
cargo install --locked --git https://github.com/vlie-dev/vlie --tag v<version> vlie vlied
```

Or build from a local checkout:

```sh
cargo build --locked --profile dist -p vlie -p vlied
./target/dist/vlie version
```

The build takes its revision from the Git checkout; to build a source
tree without one, set `VLIE_BUILD_COMMIT` to its revision. A source
build has no profile-guided optimization (PGO) profile or release
attestation, so the prebuilt [server archives](#server-archive) are the
faster and verifiable choice when one is available for your platform.

### Inspecting the installation

`vlie version --json` reports the client's build identity, its sibling
engine's editor protocol and feature lists, and whether a local daemon
is running or a remote daemon address is configured. It starts no
daemon. A failed sibling inspection gives `null` protocol and feature
fields. The LSP `initialize` response advertises the same editor
protocol and custom features, including when a remote daemon serves the
session.

### Release notices and privacy

Vlie checks GitHub for a newer release in its own stable or pre-release
channel at most once per day. The background request carries no user
identifier, project data, or installed version. A notice appears once
per newer version on terminal stderr or in the editor when it uses a
system server. Bundled servers, CI, MCP, structured output, `doctor`,
`--quiet`, and offline mode skip the check.

To disable release checks, set `release_check = false` at the top level
of your user `config.toml` (`$XDG_CONFIG_HOME/vlie/config.toml` or
`~/.config/vlie/config.toml`), or set the environment variable
`VLIE_NO_RELEASE_CHECK=1`. The user configuration directory also holds
the small release-check state file.

## Sync your project

Run this in the root of a Maven or Gradle project:

```console verified
$ vlie sync --trust
...
Success! Synced 1 module(s) to .vlie/project.json
```

The sync runs the project's own build to learn its modules, classpaths,
and source roots. It uses the project's `mvnw` or `gradlew` when there
is one, and `mvn` or `gradle` otherwise, so install a JDK and the build
tool first. A first sync also downloads the project's dependencies.
Bazel projects (Bazel 7–9) sync with the same command; see
[Build tools and sync](build-tools.md) for build-specific options.

`--trust` lets Vlie run that build, and remembers the grant for this
workspace. A build script is code, so grant trust only to a project
whose build you would run yourself. `vlie trust --revoke .` withdraws
it.

If part of the build fails, such as a compile step, the sync ends with
`with failures` and names what failed. Fix the build and run
`vlie sync --resync`.

## Check it

`vlie check` analyzes the Java and Kotlin files. It exits `0` when it
finds no error:

```console verified
$ vlie check
...
No issues found.
```

To see a finding, add a file with a type error and check again. `vlie`
reports the file, line, and column, and exits `1`:

```console verified exit=1
$ printf 'class Broken {\n    int count = "one";\n}\n' > src/main/java/Broken.java
$ vlie check
...
src/main/java/Broken.java:2:17: error[J08001]: Incompatible types: 'String' cannot be converted to 'int'. Convert the value, or change the declared type.
```

Delete `src/main/java/Broken.java` afterwards. Run `vlie sync` again
after you change the build files.

## Open it in an editor

Follow the page for your editor:
[Visual Studio Code](editors/vscode.md), [Neovim](editors/neovim.md),
[Vim](editors/vim.md), [Emacs](editors/emacs.md),
[Helix](editors/helix.md), [Sublime Text](editors/sublime.md), or
[Zed](editors/zed.md). Each editor integration starts `vlie lsp`.
