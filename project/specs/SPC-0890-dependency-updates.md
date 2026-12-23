---
id: SPC-0890
artifact: spec
status: live
revised: 2026-12-23
---

# Dependency updates

`.github/dependabot.yml` configures Dependabot version checks on the default
branch for the following locations.

| Ecosystem | Locations |
| --------- | --------- |
| Cargo | Repository root and `fuzz/` |
| npm | `editors/sublime/`, `editors/vim/coc-vlie/`, and `editors/vscode/` |
| GitHub Actions | Repository root, which selects the workflows in `.github/workflows/` |

The schedule is Monday at 09:00 UTC for all three ecosystems. Each ecosystem
has one group for minor and patch version updates. Major updates go through
normal review. Security updates use individual pull requests. The repository
policy keeps GitHub's Grouped security updates setting disabled.

Maintainers triage alerts promptly and target a merge within seven calendar
days of the alert. Review and required CI through Merge Queue apply to security
fixes. Maintainers record the blocker and next action in the alert or pull
request when the target cannot be met.

`.github/workflows/dependabot.yml` runs the metadata job from the default
branch and uses `tools/check-contribution.py` to prepare squash text. The
contribution check accepts an open Dependabot pull request targeting `main`
from the same repository when its commits match the reviewed head, are signed
and verified by GitHub, and only modify supported dependency manifests,
lockfiles, or direct workflow YAML files under `.github/workflows/`. Generated
squash text includes a reference to the pull request.
