# Vlie workflow

## From issue to implementation

Vlie's [project record](project/README.md) describes the implemented
system and its requirements. Use GitHub for unfinished work. Link
related issues by number and keep the same issue open through
verification.

- **Feature** tracks a capability from evidence and design to code,
  tests, and acceptance. Use it for architecture work and diagnostic
  groups.
- **Bug** records a reproduction, expected behavior, owning mechanism,
  and regression check.
- **Research** records a question, method, findings, and follow-up work.

Use plain titles. Begin with the roadmap wave, blocking dependencies,
and `Addresses` or `Violates` requirements when known. Apply one label
from each of the `type`, `area`, `lang`, `priority`, and `track` axes.
The canonical set lives in
[`.github/setup-labels.sh`](.github/setup-labels.sh).

Read the current specification and requirement before changing behavior.
If no specification covers the behavior, agree on the design in the
issue first. Land behavior changes with the updated specification and
requirement test links.

## Branches and verification

Work on a branch based on `main`. Keep each change reviewable and run
the verification tiers locally:

| Command                | When                        | Scope                                                                                                                                |
| ---------------------- | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `mise run verify-fast` | During implementation       | Changed crates and the crates that read a changed file, the gold fixtures the change is likeliest to break, and relevant meta checks |
| `mise run verify`      | Before committing           | Formatting, codegen, workspace Clippy, the tests of every affected crate, and relevant gold, dependency and Markdown checks          |
| `mise run verify-push` | Before pushing and queueing | Workspace suite, full gold and edit trials, rustdoc, doctests, build, and applicable dependency, grammar and editor checks           |

Use one Cargo test invocation per worktree. The verifier coordinates
concurrent builds across worktrees. Run `mise run worktree-seed --force`
before the first build in a new parallel worktree when you have a
compatible local build tree to copy. `--force` replaces the worktree's
`target/debug`, which building `xtask` for the command has created. The
command refuses while a build runs in either worktree.

Pull requests get formatting, codegen, workflow lint, Markdown, SPDX
header, Python-file policy, and contribution checks.
`cargo xtask check-python` refuses any tracked `.py` file outside the
short allowlist for `editors/sublime/` (corpus and test data excluded),
and any call of Python in a workflow, a local action or `tools/`, except
the Sublime Text workflow. This includes explicit Windows interpreter
executables such as `python.exe` and `py.exe`. An invalid tracked-file
inventory or unreadable command source fails the policy check. So
building, checking, and releasing Vlie requires only the Rust,
JVM/Kotlin, Node.js, and auxiliary tools pinned in the root `mise.toml`
(and no Python toolchain). Unless no Rust check reads what changed, they
also get Clippy, the API documentation, the tests of the changed crates
and of all their transitive dependents, and the gold fixtures that
`cargo xtask verify --fast` picks for the change. A change to the root
`Cargo.toml` or `Cargo.lock` selects the entire workspace and all gold
fixtures. A change to a workflow or a tool gets the tests of
`vlie-xtask`, which hold those to their rules, and a change to a file of
an editor client, the guide, or the grammars that a Rust test reads gets
the tests of that crate. A changed manifest, grammar or editor gets the
dependency, grammar or editor checks. The merge queue and the nightly
run get every test.

Test subjects are declared in `.config/test-jobs.toml`. A subject owns
whole test packages or the modules and integration targets of one larger
package. The planner checks the manifests against these subjects,
requiring one owner for every companion crate. Each subject checks its
own nextest inventory so every runnable test has one owner.
`cargo xtask test-jobs` validates subject ownership and fixture job
names before it creates the gold lists. Each subject builds its own
instrumented tests and runs each once, generating both its verdict and
its coverage. A crate names the tools its tests start under
`[package.metadata.vlie]` in its manifest. Each subject installs only
the tools it needs. The coverage comparison check is informational. The
job time target is ten minutes, with the main build exempt, and never
fails a run.

Merge Queue runs every test on the synthetic merge commit, including
applicable dependency, grammar, and editor checks. It skips the Rust
jobs for a change that no Rust check reads. The required check is
**CI**, and all of its jobs run on Linux. `ci.yml` selects what a change
can affect, with the rules in
`crates/tools/vlie-xtask-verify/src/verify/scope.rs` that
`mise run verify` uses as well, and calls one workflow per area:
`policies.yml`, `code-checks.yml`, `build-and-test.yml`, `grammars.yml`,
`editors.yml`, and `guide.yml`. `binaries.yml` builds `vlie`, `vlied`,
and the tests once for each commit, and the other jobs download what
they run. A second run of the same commit, such as one after the merge
queue, takes that build and compiles nothing. CodeQL code scanning is
off: its analyses held the runners the merge queue needs. Use
`workflow_dispatch` of `ci.yml` for a full main verification run before
tagging.

The merge queue checks up to eight entries concurrently, with one pull
request per entry and `ALLGREEN` required. Each entry contains the
changes ahead of it and selects applicable checks against the entry
ahead. Every entry has its own concurrency group and runs the required
gate independently. Each commit landing on `main` has passed its own
gate. If several entries land together, the push to `main` reuses the
result, coverage and compiler cache of the exact last commit.

`nightly.yml` is the only scheduled workflow. When `main` has moved, it
runs the full CI and everything the merge queue doesn't: the editors on
Linux, macOS, and Windows, the grammars, local IPC and the daemon on the
other systems, the memory and counted-work checks, the corpora, the
compiler oracle, and an hour of fuzzing for each target. The dependency
policy runs every night, because advisories appear without new commits.
The **Report** job lists each part's result.

On `main`, the run then publishes its release builds as the pre-release
`nightly-YYYYMMDD` and keeps the newest seven. A failure of `corpora`,
`oracle`, `lsp-budgets`, `kotlin-probes`, `first-use`, `memory`, `fuzz`
or `coverage`, or a missed budget, doesn't stop it: the text of the
pre-release names what failed. Every other part has to pass.
`crates/tools/vlie-xtask/src/nightly/parts.rs` holds the list. A run in
which any part fails is red. It opens the issue labeled
`nightly-failure`, or comments on it, and the next run that passes
closes it.

Each part is a workflow of its own, which CI and the nightly run call
and you can start by hand:

| Workflow                   | Name on GitHub                 | What it checks                                        |
| -------------------------- | ------------------------------ | ----------------------------------------------------- |
| `build-and-test.yml`       | Test: Crates and gold fixtures | The tests of the crates and the gold fixtures         |
| `code-checks.yml`          | Check: Code                    | Clippy, API docs, EditorConfig, and MSRV              |
| `corpora.yml`              | Test: All corpora              | Every corpus, one language after another              |
| `corpus.yml`               | Test: One corpus               | `vlie check` on the Java, Kotlin, or mixed corpus     |
| `coverage.yml`             | Check: Coverage                | What unit tests and gold fixtures cover               |
| `editors.yml`              | Editor: All                    | Every editor integration, or the ones you name        |
| `first-use.yml`            | Performance: First use         | First-use answers and clean installation              |
| `fuzz.yml`                 | Test: Fuzzing                  | An hour of fuzzing for each target in `fuzz/`         |
| `grammars.yml`             | Check: Grammars                | The grammars and editing rules                        |
| `guide.yml`                | Check: User guide              | The user guide's links and pages                      |
| `kotlin-probes.yml`        | Performance: Kotlin probes     | Memory and counted work on Kotlin probes              |
| `lsp-budgets.yml`          | Performance: Language server   | Language server correctness, counters, editing memory |
| `memory.yml`               | Performance: Memory            | The memory budgets of the server and the batch check  |
| `oracle.yml`               | Test: Compiler oracle          | Agreement with the compilers' own diagnostic tests    |
| `parallel-determinism.yml` | Test: Parallel determinism     | Equal results from one, two, and every worker         |
| `platforms.yml`            | Test: Platforms                | Local IPC, the daemon, and end-to-end scenarios       |
| `policies.yml`             | Check: Policies                | Contribution, static checks, and dependencies         |

Parallel determinism and the server-backed editor checks take the debug
programs from `binaries.yml`. CI selects this build only when one of
those checks is selected. Instrumented tests start when their selection
and test environment are ready. At night, the release builds run
independently of the normal debug build. A corpus, the oracle and the
release-profile checks take their programs from the release builds.
Workflows that need shared binaries call `binaries.yml` themselves when
started by hand (`standalone`).

Release builds run in the nightly and release pipelines. Their automated
checks measure memory and counted work and check answers. Timing
benchmarks can be started by hand. Issue #4142 tracks the separate
benchmark run.

Add a check that needs a schedule to `nightly.yml`, as a workflow with
`workflow_call` and `workflow_dispatch` and no schedule of its own.
`editors.yml` calls one workflow per editor, `editor-<name>.yml`. Each
has a **Checks** job, and an **End to end** job for Java, Kotlin, and
mixed projects. A job that isn't written yet is a skipped placeholder
that names its issue.

CI tests Neovim's oldest supported release and its stable one, both
pinned in `editors/neovim/mise.toml`. Only the nightly run tests
Neovim's nightly build. To move an editor, change its version in
`editors/<name>/mise.toml`, oldest release first for Neovim, and run
`mise lock` in that folder.

CI builds everything in the debug profile. The nightly run alone builds
release binaries: it checks the reference workspace memory budgets with
them and opens the editors against them.

A push to `main` links to a successful merge group CI run for the exact
commit when available. CI runs the full gate when the commit needs
verification. Needed builds share compiler-cache entries as they finish.
The cache maintenance workflow follows completion of CI for an exact
push to `main`. It adopts entries from its trusted merge group and the
completed CI run, then retires old keys. It compiles nothing for the
compiler cache. Replacing pending maintenance leaves the completed CI
result available for release checks. Adoption and cache retirement are
outside the required CI verdict.

### Changing a workflow

A workflow is a graph of jobs. Put what a job does into a `mise` task,
and anything that needs more than one command into `cargo xtask ci`,
`nightly`, `release` or `pgo`, where a test can run it. The tests in
`tests/crates/vlie-xtask-tests/tests/it/workflow_rules.rs` hold every
workflow and local action to these rules:

- `.github/actions/setup-mise` installs each tool, at the version in a
  `mise.toml` and with the checksum in the `mise.lock` beside it. After
  a change to a pin, run `mise lock` for all six systems. The action
  pins `mise` itself, with a checksum of its program for each of them.
- `tools/attempt.sh` runs each download, and `tools/download.sh` fetches
  a file with a pinned SHA-256. A release installs a system package from
  such a file, through `tools/install-packages.sh`, and never by its
  name.
- Each job has a time limit, each Cargo command `--locked`, and each
  action the commit of its release.
- Each upload has `overwrite: true` and says how many days it is kept: 1
  for what the same run reads, 7 for the parts of a release, 14 for
  reports, and 90 for the records of a release.
- Only `main` saves caches, except the two that later jobs of the same
  run read. A new family of cache keys needs a quota in
  `crates/tools/vlie-xtask/src/ci/caches.rs`.
- A workflow that can be started by hand limits its concurrent runs.
- The name of a workflow starts with its group, such as `Test: ` or
  `Performance: `, because GitHub sorts the list by name. `CI` and
  `Nightly` have no group, and the two steps of a release are
  `Release 1` and `Release 2`.
- Each job has a name. GitHub shows a job of a called workflow behind
  its caller, as in `Tests / Instrumented / Gold layers / Java`, so it
  doesn't repeat the caller's name. The required check is the job named
  `CI`.

## Commits and pull requests

Follow
[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).
Use the scoped form `fix(scope): imperative subject`, with a scope from
the crate's parent folder under `crates/`, a component outside
`crates/`, or a shared scope listed in `.gitmessage`. Keep the final
squash subject within 72 characters, including the GitHub PR suffix. Use
one short paragraph in the body explaining the effect and the reason.
Put detailed verification, failures, and the reasons for skipped checks
in PR comments or linked check output.

For each authored commit, use `git commit -S -s` to sign the commit and
add the [DCO sign-off](https://developercertificate.org/). The signature
verifies the commit, and the sign-off certifies your right to contribute
the work and compliance with the [clean-room policy](CLEAN_ROOM.md) and
[AI usage policy](AI_POLICY.md). Follow the [SPDX source and attribution
rules][spdx-rules].

Use `Refs: #N` for the tracked issue. Add `Closes #N` in the PR
description and final commit when the PR meets the issue's acceptance
criteria. Use `Refs: #N` by itself for partial work. The `Refs:` line is
the final non-sign-off trailer, followed by any DCO sign-offs. The
contribution check verifies every human commit has its author's
sign-off, using the full SHA-1 or SHA-256 commit IDs.

```text
fix(frontend): accept qualified interface defaults

Apply the override check to direct superinterfaces.

Closes #123
Refs: #123
Signed-off-by: Example Contributor <contributor@example.com>
```

GitHub uses the PR title and description for the squash commit. Before
entering the queue, ensure they read as the final commit message. After
review and the required checks, use Merge Queue to squash. Verify the
resulting message on `main` when testing a rule or template change.

## Dependency updates

[Dependabot](.github/dependabot.yml) checks Cargo, npm packages, and
GitHub Actions every Monday at 09:00 UTC. It groups minor and patch
version updates by ecosystem. Keep GitHub's Grouped security updates
setting disabled so security fixes arrive individually.

Every Dependabot pull request goes through normal review, required CI,
and Merge Queue. This includes grouped minor and patch updates, major
version updates, and security fixes.

Triage security alerts promptly and aim to merge a fix within seven
calendar days of the alert. If a blocker prevents merging within seven
days, record the blocker and next action in the alert or its pull
request.

CI accepts GitHub-verified Dependabot commits that modify supported
dependency manifests, lockfiles, workflows, or local actions, as
`.github/dependabot.yml` lists them. The metadata workflow runs from
`main` and prepares the squash title, short body, and `Refs` link to the
PR itself. It verifies the fetched PR number, reviewed head, and
complete commit and changed-file listings without duplicate entries. The
metadata job leaves valid squash text untouched. The bot's verified
identity supplies provenance for these generated updates. Human
contributions require author DCO sign-off.

## Review

Review behavior against the issue and the requirements. Check that the
change fixes the owning mechanism, exercises the affected paths,
preserves crate boundaries, follows the
[clean-room policy](CLEAN_ROOM.md) and [AI usage policy](AI_POLICY.md),
and updates the record. Report the first failing checks and the number
of cases affected. Distinguish blocking defects from suggestions and
cite the affected file, rule, or reproduction.

## Releases

A change that breaks a public surface listed in `SPC-0785` is classified
when it is proposed. Before 1.0, a release (`0.0.N-pre-alpha` or minor)
needs an entry under a `### Breaking` heading in its `CHANGELOG.md`
section; from 1.0 it needs a major release.

Use a SemVer stage suffix for pre-releases. Each numeric `X.Y.Z` is used
once across all stages.

| Stage             | Milestone versions                          |
| ----------------- | ------------------------------------------- |
| Pre-alpha         | `0.0.2-pre-alpha` through `0.0.5-pre-alpha` |
| Alpha             | `0.1.0-alpha` through `0.21.0-alpha`        |
| Beta              | `0.22.0-beta`                               |
| Release candidate | `0.23.0-rc`                                 |
| Stable            | `1.0.0`                                     |

Minor releases add milestone features. Patches fix a released minor and
retain its suffix, such as `0.1.1-alpha`. Pre-alpha fixes ship in the
next pre-alpha release. The beta includes every planned feature and the
release candidate contains fixes for the 1.0 criteria. Later previews
also carry a suffix, such as `1.1.0-beta`.

Run `cargo xtask release-notes prepare` to preview a release. The
command starts from the highest SemVer tag. Use `--next minor` or
`--next major` to increment that component and reset lower components.
Specify a stage change with `--version`, for example
`--version 0.1.0-alpha`. A major bump from a suffixed version or a minor
bump from pre-alpha requires an explicit version. Pass
`--channel pre-release` for a suffixed version or `--channel release`
for a stable version to verify the channel. The milestone name matches
the full tag, such as `v0.0.2-pre-alpha`. Before starting release
preparation, ensure the matching milestone exists, close or move its
open issues, and close the milestone. Release preparation
(`release-prepare.yml`) requires a closed milestone with zero open
issues.

Rerun the same command with `--apply` on a clean release branch. Review
the manifests, lockfiles, Agent Skills (`skills/*/SKILL.md`), and
changelog in the release PR. After the PR merges, preparation needs a
passed CI run on that exact `main` commit in which the Rust jobs ran. A
run of the merge queue or of the push to `main` counts. If neither ran
those jobs, start `ci.yml` by hand on `main`. Then run **Release
preparation** (`.github/workflows/release-prepare.yml`) manually on that
commit before creating any tag. Preparation uses debug builds only,
checks every manifest version, changelog notes, the closed milestone, CI
status, and that each tool the release installs has a pinned download,
runs the shared packaging workflow
(`.github/workflows/release-package.yml`), and exercises the local
installers, Linux packages, and acceptance tests without publishing.
Once preparation passes, sign and push `v<version>`. The tag triggers
`.github/workflows/release.yml`, which requires that passing preparation
run on the exact tagged commit before starting any build, then builds
optimized binaries, signs, packages, attests, verifies the final files,
repeats the Linux package and acceptance tests on them, and publishes.
Each of the two workflows ends with a report in its summary. During
pre-alpha, GitHub Releases distributes the server and VSIX files.
Publishing the `coc-vlie` extension to npm is off until the repository
variable `PUBLISH_NPM` is `true`. Then the release workflow publishes a
`coc-vlie` pre-release under the `next` tag and a stable version under
`latest`. A manual run of `release.yml` is not part of releasing, and
stays available to test changes to the optimized build itself.

Two optimization passes of the engine (`cargo xtask pgo`) are off: a tag
always builds the plain `dist` profile. A manual run of `release.yml`
can turn on each of them, alone or together: `pgo` for profile-guided
optimization on every platform, and `bolt` for the layout by BOLT of the
Linux engines except x64 musl. With one of them, `measure` times the
engine against the plain `dist` engine on the training projects. To turn
a pass on for releases, change what `Passes::of_run` in
`crates/tools/vlie-xtask-release/src/release/passes.rs` gives a run that
publishes.

npm authenticates the publishing job by trusted publishing, with no
stored token. An owner of the `coc-vlie` npm package sets this up once,
under the package's trusted publisher settings: GitHub Actions,
repository `vlie-dev/vlie`, workflow `release.yml`, allowed to publish.
npm offers those settings only for a package that exists, so the
package's first version is published by hand from an owner's interactive
`npm login`. npm also gives a package's first version the `latest` tag,
whatever tag it was published with, so the owner decides which version
that is (REQ-6064). Do this before you turn publishing on, or the
`npm-coc-vlie` job fails after the GitHub release is public.

The release workflow also publishes the user guide to `vlie.dev` while
the repository variable `PUBLISH_SITE` is `true`. An owner sets that up
once: GitHub Pages with the GitHub Actions source and the custom domain
`vlie.dev`, and a `github-pages` environment that admits `v*` tags
(SPC-0884). The guide replaces whatever the domain serves before that.

Each release asset has a CycloneDX SBOM (a `.deb` or `.rpm` shares its
glibc archive's) and signed attestations. After downloading a release
into one directory with `SHA256SUMS`, run
`tools/verify-release.sh v0.0.N <directory>` (needs `gh` 2.68 or later
and `jq`; the directory must hold every asset) to check the checksums,
build provenance, and SBOMs. The release workflow runs the same script
on the draft before it publishes. A manual release workflow run attests
its assets and verifies them against its own ref, so the path can be
checked without a tag.

[spdx-rules]: CODING_GUIDELINES.md#license-headers
