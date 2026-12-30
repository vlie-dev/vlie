---
id: SPC-0890
artifact: spec
status: live
revised: 2026-12-23
states: []
---

# Dependency updates

## Status

| Field                | Value                                                                                                                                            |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state | **Implemented**                                                                                                                                  |
| Owning paths         | `.github/dependabot.yml`, `.github/workflows/dependabot.yml`, `crates/vlie-xtask/src/contribution.rs`, and `crates/vlie-xtask/src/contribution/` |

## Schedule and review

`.github/dependabot.yml` configures Dependabot version checks on the
default branch for the following locations.

| Ecosystem      | Locations                                                                                                 |
| -------------- | --------------------------------------------------------------------------------------------------------- |
| Cargo          | Repository root and `fuzz/`                                                                               |
| npm            | `.github/actions/upload-files/`, `editors/sublime/`, `editors/vim/coc-vlie/`, and `editors/vscode/`       |
| GitHub Actions | Repository root, which selects the workflows in `.github/workflows/`, and `.github/actions/upload-files/` |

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
supported dependency manifests, lockfiles, or direct workflow YAML files
under `.github/workflows/`. The supported manifests include
`editors/vscode/test/e2e/maven/pom.xml`, which receives security updates
only. Generated squash text includes a reference to the pull request.
