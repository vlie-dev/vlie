# Supported platforms and versions

This page lists what Vlie runs on, what it analyzes and how long a
release gets fixes.

## Operating systems and architectures

Each release has a server archive and a VSIX for these platforms:

| Platform          | System       | Architecture | Requires            |
| ----------------- | ------------ | ------------ | ------------------- |
| linux-x64-glibc   | Linux, glibc | x64          | glibc 2.35 or later |
| linux-arm64-glibc | Linux, glibc | arm64        | glibc 2.35 or later |
| linux-x64-musl    | Linux, musl  | x64          | Statically linked   |
| linux-arm64-musl  | Linux, musl  | arm64        | Statically linked   |
| darwin-x64        | macOS        | x64          | macOS 11 or later   |
| darwin-arm64      | macOS        | arm64        | macOS 11 or later   |
| win32-x64         | Windows      | x64          | No stated minimum   |
| win32-arm64       | Windows      | arm64        | No stated minimum   |

The linux-x64-glibc and linux-arm64-glibc binaries also come as `.deb`
and `.rpm` packages, which require glibc 2.35 or later.

## Languages

| Language                 | Versions   |
| ------------------------ | ---------- |
| Java language releases   | 8 to 27    |
| Kotlin language versions | 2.0 to 2.5 |

A project that declares a Kotlin version older than 2.0 opens and is
analyzed by the rules of 2.0. Vlie doesn't promise that the result
matches that compiler. Compiled libraries are read whatever Kotlin
release from 1.0 on built them.

## JDKs and build tools

Sync runs your project's own build, and sync and analysis read a JDK.
The table lists the toolchain the Vlie project pins and the legacy one
it tests sync with.

| Tool                      | Tested versions            |
| ------------------------- | -------------------------- |
| JDK for sync and analysis | 11 (with Gradle 5.5.1), 25 |
| Gradle                    | 5.5.1, 9.9.3               |
| Maven                     | 3.10.2                     |

## Editors

| Editor                             | Minimum version                         |
| ---------------------------------- | --------------------------------------- |
| [VS Code](editors/vscode.md)       | 1.91.0                                  |
| [Neovim](editors/neovim.md)        | 0.11                                    |
| [Vim](editors/vim.md)              | coc.nvim 0.0.82; ALE: no stated minimum |
| [Emacs](editors/emacs.md)          | No stated minimum                       |
| [Helix](editors/helix.md)          | No stated minimum                       |
| [Sublime Text](editors/sublime.md) | No stated minimum                       |
| [Zed](editors/zed.md)              | No stated minimum                       |

## How long a release gets fixes

| Vlie version  | Supported                                                             |
| ------------- | --------------------------------------------------------------------- |
| Before 1.0    | The latest release, including pre-releases                            |
| 1.0 and later | The latest release, which is on the latest minor of the current major |

Upgrade to a supported version to receive a fix, including a security
fix. The
[security policy](https://github.com/vlie-dev/vlie/blob/main/SECURITY.md)
says how to report a vulnerability.
