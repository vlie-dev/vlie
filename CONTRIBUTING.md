# Contributing to Vlie

Read the [workflow](WORKFLOW.md), the
[clean-room policy](CLEAN_ROOM.md), the [AI usage policy](AI_POLICY.md),
the [code of conduct](CODE_OF_CONDUCT.md), and the relevant part of the
[project record](project/README.md). Report a suspected vulnerability
privately, following the [security policy](SECURITY.md), not in a public
issue.

## Set up the checkout

Install [mise](https://mise.jdx.dev/getting-started.html), then from the
repository root:

```sh
mise trust
mise install
mise run hooks
```

`mise install` provisions the pinned contributor toolchain: Rust (via
`rust-toolchain.toml`), Java 27, Kotlin (the release
`tests/oracle/reference.toml` pins), Node.js, Gradle, Maven,
`cargo-nextest`, `actionlint`, `shellcheck`, `cargo-about`,
`cargo-deny`, the Markdown formatters and linters, `mdBook`, `lychee`,
and `cargo-fuzz`. No Python toolchain is required to build, check, or
release Vlie. Only the Sublime Text package under `editors/sublime/`
pins Python in its own `mise.toml`, because Sublime Text runs its
package plugin in Python.

Set up [verified commit signing][commit-signing]. Each author also
certifies the
[Developer Certificate of Origin](https://developercertificate.org/) and
compliance with the [clean-room policy](CLEAN_ROOM.md) and
[AI usage policy](AI_POLICY.md) by adding a sign-off to their own
commits. Use `git commit --signoff` with signing enabled, or
`git commit -S -s`.

## Clean-room development and AI usage

Vlie is an independent, clean-room implementation under Apache-2.0. Base
contributions on public specifications, publicly documented formats, and
observable behavior of open-source compilers (`javac`, `kotlinc`) and
build tools. Public open-source compiler code may be consulted only to
understand unspecified behavior—never copy, port, or translate compiler
code into Vlie, and never use proprietary or EULA-restricted tooling
internals or confidential employer/NDA materials.

AI coding tools are welcome when a human contributor reads, verifies,
and owns every submitted line. See [CLEAN_ROOM.md](CLEAN_ROOM.md) and
[AI_POLICY.md](AI_POLICY.md) for the full policies, including guidance
for contributors with recent access to proprietary Java or Kotlin
tooling.

## Work on an issue

1. Choose an issue or open one using an
   [issue template](.github/ISSUE_TEMPLATE/).
2. Create a branch from `main`. Read the relevant specification and
   requirements.
3. Add the smallest regression check that proves the change, following
   the [coding](CODING_GUIDELINES.md) and
   [testing](TESTING_GUIDELINES.md) guidelines.
4. Record behavior changes in the owning specification under
   `project/specs/` (and in the relevant [user guide](guide/README.md)
   page when user-facing workflows change). Do not extend `README.md` in
   feature or fix pull requests; `README.md` stays a short front page.
5. For new source files, add the
   [SPDX headers](CODING_GUIDELINES.md#license-headers). Record new
   authors in [CONTRIBUTORS.md](CONTRIBUTORS.md).
6. Use `mise run verify-fast` while iterating, `mise run verify` before
   committing, and `mise run verify-push` before pushing or queuing the
   change.
7. Open a PR using the [template](.github/pull_request_template.md).
   Save detailed verification in a PR comment or linked check output.

See the
[corpus specification](project/specs/SPC-0820-check-corpus-harness.md)
for corpus preparation and measurements. The `check-corpus` report
starts with the delta against each project's last comparable run and
collapses unchanged projects. Explicit `--jobs` is capped at the
available cores. With `--detach`, the log ends with
`check-corpus exit: <code>`. Baselines and downloaded snapshots resolve
under the workspace root, and `--list` prints absolute snapshot paths.
Use `mise tasks ls` to find runnable checks.

## Editing Agent Skills

When editing a skill under `skills/<name>/SKILL.md`:

- Keep its summary under 60 words and its body at or below 120 lines.
- Include a nonempty `keywords` list and match `vlie-skill-version` to
  the workspace package version in `Cargo.toml`.
- Rely on live CLI help and `api()` discovery rather than duplicating
  flag, signature, or type lists.
- Put longer examples in `skills/<name>/references/` and write each
  `vlie` invocation in a fenced `sh` or `console` block on one line.
- Fenced `starlark` examples run through `vlie eval` in dry-run mode
  with diagnostic verification against a fresh Java and Kotlin fixture.

Verify skill changes locally:

```sh
cargo build -p vlied
cargo test -p vlie --test it skills_check
```

`mise run verify-fast` and `mise run verify` run the client crate and
script-host ranking tests when skill files change. See the
[Agent Skills contract](project/specs/SPC-0750-cli-command-surface.md#agent-skills).

## Benchmarks and nightly gates

- **Workspace startup indexing:** after `mise run corpus-prepare` and an
  optimized build of `vlie` and `vlied`, run
  `cargo xtask bench workspace --files 50000 --out tests/.cache/startup-bench`
  to compare cold and warm indexing against the 10 s and 2 s targets
  (default 100,000 files for memory measurements).
- **Corpus solver-state check:** run
  `VLIE_PHASES=1 cargo run --release -p vlie-corpus -- check-corpus --no-cache`
  to report `escaped_solver_state` per corpus project (types replaced by
  an error at the inference fixup boundary).
- **Memory budget (50,000-file generated workspace, Linux with JDK,
  Kotlin stdlib, and GNU `time`):**

```sh
cargo build --locked --release -p vlie -p vlied -p vlie-bench
target/release/vlie-bench bench memory --binary target/release/vlie
```

Each checkpoint reports the largest Salsa memo families, Salsa's
lower-bound attributed bytes, and remaining RSS (default server memory
limit: 1907 MiB, configurable via `[analysis] memory_limit`).

- **Keystroke reparse (5 ms budget, 5,000-line Java/Kotlin files in full
  and diet modes):**

```sh
mise run bench-keystroke-check
```

- **Interactive LSP latency and 5,000-edit memory growth:** after
  building release benchmark binaries and preparing the corpus project:

```sh
target/release/vlie-bench bench lsp --project hikaricp --runs 1 --gate
target/release/vlie-bench bench lsp --project kittinunf-result --runs 1 --gate
```

- **Reference search latency (50 ms package-private and 200 ms common
  public p95 repeated budgets; 5 s first common public search):**

```sh
target/release/vlie-bench bench references --gate
```

- **First-use timing (60 s cached budget, syntax before sync ends):** on
  Linux with assembled release assets, Maven, Gradle, and Android SDK:

```sh
cargo xtask release-first-use dist VERSION report.json
```

## Installed-client, acceptance, and smoke checks

- **Installed-client CI checks:** open Maven and Gradle fixtures in a
  bundled local VS Code extension and headless Neovim to verify
  dependency resolution, sync, navigation, and diagnostics. See
  [`.github/workflows/editor-vscode.yml`](.github/workflows/editor-vscode.yml)
  and
  [`.github/workflows/editor-neovim.yml`](.github/workflows/editor-neovim.yml)
  for reproduction commands.
- **Linux release acceptance scenario:** exercises assembled release
  artifacts on mixed Java/Kotlin projects and a cross-language MCP
  caller query; see [the scenario](tools/acceptance/scenario.md).
- **Release smoke checks:** run `cargo xtask release-smoke <binary>`,
  `tools/release-smoke.sh <binary>` (Linux/macOS), or
  `./tools/release-smoke.ps1 -Binary <binary>` (Windows).

## Fuzzing

To run the 30-second extension manifest fuzz check locally with the
pinned nightly and `cargo-fuzz`:

```sh
rustup toolchain install nightly-2026-12-23 --profile minimal
mise install rust cargo:cargo-fuzz
mkdir -p fuzz/corpus/extension_manifest
mise exec cargo:cargo-fuzz -- rustup run nightly-2026-12-23 cargo fuzz run \
  extension_manifest --no-default-features \
  fuzz/corpus/extension_manifest fuzz/seeds/extension_manifest -- -max_total_time=30
```

CI fuzzes every target in `fuzz/` for an hour each night. To reproduce a
crash artifact (`fuzz-crash-<target>`), pass the downloaded file to the
target (add `--no-default-features` for `extension_manifest`):

```sh
mise exec cargo:cargo-fuzz -- rustup run nightly-2026-12-23 cargo fuzz run \
  <target> <crash-file>
```

[commit-signing]:
  https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification
