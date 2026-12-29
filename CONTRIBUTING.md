# Contributing to Vlie

Read the [workflow](WORKFLOW.md), the
[code of conduct](CODE_OF_CONDUCT.md), and the relevant part of the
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
`rust-toolchain.toml`), Java 27, Kotlin 2.4, Node.js, Gradle, Maven,
`cargo-nextest`, `actionlint`, `shellcheck`, `cargo-about`,
`cargo-deny`, the Markdown formatters and linters, `mdBook`, `lychee`,
and `cargo-fuzz`. No Python toolchain is required to build, check, or
release Vlie. Only the Sublime Text package under `editors/sublime/`
pins Python in its own `mise.toml`, because Sublime Text runs its
package plugin in Python.

Set up [verified commit signing][commit-signing]. Each author also
certifies the
[Developer Certificate of Origin](https://developercertificate.org/) by
adding a sign-off to their own commits. Use `git commit --signoff` with
signing enabled, or `git commit -S -s`.

## Work on an issue

1. Choose an issue or open one using an
   [issue template](.github/ISSUE_TEMPLATE/).
2. Create a branch from `main`. Read the relevant specification and
   requirements.
3. Add the smallest regression check that proves the change, following
   the [coding](CODING_GUIDELINES.md) and
   [testing](TESTING_GUIDELINES.md) guidelines.
4. For new source files, add the
   [SPDX headers](CODING_GUIDELINES.md#license-headers). Record new
   authors in [CONTRIBUTORS.md](CONTRIBUTORS.md).
5. Use `mise run verify-fast` while iterating, `mise run verify` before
   committing, and `mise run verify-push` before pushing or queuing the
   change.
6. Open a PR using the [template](.github/pull_request_template.md).
   Save detailed verification in a PR comment or linked check output.

See the
[corpus specification](project/specs/SPC-0820-check-corpus-harness.md)
for corpus preparation and measurements. Use `mise tasks ls` to find
runnable checks.

[commit-signing]:
  https://docs.github.com/en/authentication/managing-commit-signature-verification/about-commit-signature-verification
