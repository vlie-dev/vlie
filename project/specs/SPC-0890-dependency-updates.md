---
id: SPC-0890
artifact: spec
status: live
revised: 2026-12-31
states: []
---

# Dependency updates

## Status

| Field                | Value                                                                                                                                                                      |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                            |
| Owning paths         | `.github/dependabot.yml`, `.github/workflows/dependabot.yml`, `crates/tools/vlie-xtask-verify/src/contribution.rs`, and `crates/tools/vlie-xtask-verify/src/contribution/` |

## Schedule and review

`.github/dependabot.yml` configures Dependabot version checks on the
default branch for the following locations.

| Ecosystem      | Locations                                                                                                   |
| -------------- | ----------------------------------------------------------------------------------------------------------- |
| Cargo          | Repository root, `editors/zed/`, and `fuzz/`                                                                |
| npm            | `editors/sublime/`, `editors/vim/coc-vlie/`, `editors/vscode/`, and `grammars/`                             |
| GitHub Actions | Repository root, which selects the workflows in `.github/workflows/`, and each action in `.github/actions/` |

The schedule is Monday at 09:00 UTC for all three ecosystems. Each
ecosystem has one group for minor and patch version updates. Security
updates use individual pull requests. The repository policy keeps
GitHub's Grouped security updates setting disabled.

The npm updates skip `@types/vscode`. `vsce` refuses to package the
extension when that version is newer than `engines.vscode`, so both
change together by hand.

Every Dependabot pull request goes through normal review, required CI,
and Merge Queue. This includes grouped minor and patch updates, major
version updates, and security fixes.

Maintainers triage alerts promptly and target a merge within seven
calendar days of the alert. They record the blocker and next action in
the alert or pull request when the target cannot be met.

`.github/workflows/dependabot.yml` runs the metadata job from the
default branch and uses `cargo xtask check-contribution` to prepare
squash text. The contribution check accepts an open Dependabot pull
request targeting `main` from the same repository when its commits match
the reviewed head, are signed and verified by GitHub, and only modify
supported files. The fetched PR must have the requested number, and
complete commit and changed-file listings must contain unique commit IDs
and file paths. Those are the manifests and lock files of each location
in `.github/dependabot.yml`, which the check reads, the workflows, and
the local actions. The configured root Cargo workspace includes the
member manifests listed in its `Cargo.toml`. Also supported is
`editors/vscode/test/e2e/maven/pom.xml`, which receives security updates
only. A refused pull request gets an error annotation with every cause.
Generated squash text includes a reference to the pull request.

Dependabot pushes an update and edits the text of its pull request right
after, and each starts CI. `ci.yml` names the run for the edit
`CI (text edit)`. That run checks nothing and doesn't stop the run of
the commit, and the metadata job leaves it out, so each update is
checked and prepared once. The metadata job has a write token, which
only its last step gets. It checks out the default branch, and its
`workflow_run` event belongs to that branch, so it reads only caches
that `main` saved. Runs for one branch wait for each other. The metadata
job resolves the open Dependabot PR for the completed run's branch and
head. It finishes without an edit if there is no match or the PR already
has valid squash text, and fails if several PRs match or the head
changes.

In the required CI, the contribution check of an update is built from
the base commit, without a cache or a token, so an update can't change
the check that accepts it.

## Audits

The `dependencies` job of `policies.yml` runs for a change to a
manifest, a lock file, a tool pin or the policy itself, and every night.
It checks the workspace and the Zed extension with `cargo deny` against
`deny.toml`. For the fuzz targets, which are never shipped, it checks
advisories, bans, and sources but no licenses, after it brings their
lock file up to date with the workspace. `npm audit` reads the lock file
of `editors/vscode`, `editors/vim/coc-vlie`, and `grammars`. An advisory
of high or critical severity fails the job. Lower ones are printed:
these packages are build tools that read only the repository's own
files. A failed check doesn't hide the ones after it.
