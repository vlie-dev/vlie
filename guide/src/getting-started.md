# Getting started

This page installs Vlie, syncs a Maven or Gradle project, checks it and
opens it in an editor.
[Supported platforms and versions](supported-platforms.md) lists what it
needs.

## Install

Install the server, which is the `vlie` command and `vlied`, the engine
it runs. For Visual Studio Code alone, the [VSIX](editors/vscode.md)
already holds both.

### Server archive

On Linux or macOS, the installer puts both in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh
```

On Windows, in PowerShell 7 or later:

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1 | Invoke-Expression
```

Or download the archive for your platform from
[GitHub Releases](https://github.com/vlie-dev/vlie/releases), extract
it, and keep `vlie` and `vlied` together in one directory. Add that
directory to your `PATH`, then check the installation:

```console verified
$ vlie version
vlie ...
```

### Linux packages

On Debian, Ubuntu, Fedora and RHEL with glibc 2.35 or later, each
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

A source build has no profile-guided optimization (PGO) profile or
release attestation, so the prebuilt [server archives](#server-archive)
are the faster and verifiable choice when one is available for your
platform.

### Release notices and privacy

Vlie checks GitHub for a newer release in its own stable or pre-release
channel at most once per day. The background request carries no user
identifier, project data or installed version. A notice appears once per
newer version on terminal stderr or in the editor when it uses a system
server. Bundled servers, CI, MCP, structured output, `doctor`, `--quiet`
and offline mode skip the check.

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

The sync runs the project's own build to learn its modules, classpaths
and source roots. It uses the project's `mvnw` or `gradlew` when there
is one, and `mvn` or `gradle` otherwise, so install a JDK and the build
tool first. A first sync also downloads the project's dependencies.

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
reports the file, line and column, and exits `1`:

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
[Helix](editors/helix.md), [Sublime Text](editors/sublime.md) or
[Zed](editors/zed.md). Each editor integration starts `vlie lsp`.
