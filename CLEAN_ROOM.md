# Clean-room policy

Vlie is an independent, clean-room implementation of Java and Kotlin
code intelligence, licensed under Apache-2.0. This policy protects the
project, its users, and its contributors by keeping the provenance of
every line in the repository clear and verifiable.

This policy applies to all contributions to Vlie: source code, grammars,
specifications, tests, oracle fixtures, benchmarks, scripts, extensions,
documentation, and AI-assisted edits.

## Permitted sources

Contributors may base their work on:

- **Public specifications and standards:** the Java Language
  Specification (JLS), the Java Virtual Machine Specification (JVMS),
  public Kotlin language documentation and KEEPs, LSP, MCP, SARIF, the
  WebAssembly Component Model (WIT), and public Maven, Gradle, and Bazel
  documentation.
- **Publicly documented formats:** JVM class files, JAR/JMOD archives,
  and publicly documented compiler metadata schemas (such as Kotlin's
  Apache-2.0 metadata definitions).
- **Public open-source compilers and build tools:** running publicly
  distributed open-source compilers and build tools (such as `javac`,
  `kotlinc`, Maven, Gradle, and Bazel) as black-box oracles to observe
  outputs, exit codes, diagnostics, and emitted artifacts. Reading
  publicly licensed open-source compiler code solely to understand
  unspecified behavior, edge cases, or diagnostic rules is permitted,
  provided you write an original implementation from scratch and never
  copy, port, or translate compiler code into Vlie:
  - For copyleft or weak-copyleft compilers and tools (such as OpenJDK
    `javac` under GPLv2 with Classpath Exception, or Eclipse JDT/ECJ
    under EPL-2.0), never copy, port, translate, or create derivative
    works from their source code, grammars, diagnostic catalogs, or test
    suites.
  - For permissively licensed compilers and tools compatible with
    Apache-2.0 (such as `kotlinc` under Apache-2.0), Vlie still remains
    an original codebase. Do not port source files verbatim; if any
    permissively licensed grammar, schema, or excerpt is adapted with
    explicit maintainer approval, preserve all upstream copyright
    notices, SPDX headers, and `THIRD-PARTY-NOTICES.txt` attribution
    required by its license.
- **Public literature and approved dependencies:** academic papers,
  textbooks, public issue discussions, and dependencies permitted by
  `deny.toml`, with proper SPDX headers and third-party attribution.

## Prohibited sources

Contributors must not use any of the following to produce or inform a
contribution:

- **Copying or deriving from copyleft or license-incompatible code:** do
  not copy, port, translate, or derive implementations, grammar rules,
  diagnostic catalogs, or test suites from GPL, AGPL, LGPL, EPL, MPL, or
  other license-incompatible compilers, IDEs, or analyzers.
- **Proprietary, source-available, or EULA-restricted tools:** do not
  read, inspect, decompile, disassemble, copy, port, translate, or adapt
  source code or internal designs from proprietary, commercial,
  source-available, or EULA-restricted compilers, IDEs, language
  servers, static analyzers, or build-tool internals. Do not wrap,
  automate, or benchmark proprietary tools in violation of their license
  terms.
- **Confidential or non-public information:** do not use trade secrets,
  internal design documents, unreleased specifications, internal
  benchmarks, non-public test suites, or confidential knowledge obtained
  through current or former employment, contracting, or non-disclosure
  agreements.

## Contributor independence and proprietary access

If you currently have, or have previously had, access to proprietary or
confidential source code, internal design documents, or non-public
architecture of a third-party Java or Kotlin compiler, IDE, language
server, or static analyzer:

- **Verify your own obligations:** before contributing, confirm that
  your contribution complies with your current and former employment
  agreements, IP-assignment terms, non-disclosure agreements (NDAs), and
  any applicable non-compete clauses.
- **Keep contributions strictly independent:** do not draw on
  confidential knowledge, non-public designs, or proprietary internals
  in overlapping Vlie subsystems (such as parsing, type inference,
  semantic resolution, compiler-plugin modeling, or metadata handling).
  Base every contribution solely on permitted public sources.
- **When in doubt, separate or ask:** if there is any ambiguity about
  overlap with confidential material, focus on clearly non-overlapping
  areas (for example, documentation, CLI ergonomics, formatting, editor
  thin clients, build integration, or black-box tests) or check with a
  maintainer before opening a pull request—without sharing any
  confidential information.

This guidance applies to proprietary and confidential materials, not to
publicly licensed open-source compiler repositories.

## AI-assisted contributions

AI coding tools may be used under the rules in
[AI_POLICY.md](AI_POLICY.md) and the same clean-room obligations as
manual contributions:

- Do not include proprietary source code, confidential documents, or
  non-public employer materials in prompts, context, or fine-tuning
  inputs.
- Do not paste copyleft or license-incompatible source code into an AI
  tool to port, translate, or reproduce it, and do not ask an AI tool to
  imitate a proprietary or license-incompatible implementation.
- The human contributor remains personally responsible for reviewing
  every line submitted and certifying its provenance under the
  [Developer Certificate of Origin](https://developercertificate.org/).

## Tests, differential oracles, and benchmarks

- Regression fixtures committed to this repository must be minimal,
  original reproductions written by hand (see
  [TESTING_GUIDELINES.md](TESTING_GUIDELINES.md)). Do not commit
  third-party source or test code, and do not copy upstream test text
  when writing a reduced fixture.
- Public open-source compiler test suites (such as OpenJDK `javac` tests
  and Kotlin compiler test data) and approved open-source corpora may be
  fetched on demand into a local cache or ephemeral CI runner for a
  specific test or oracle run, without copying or committing them into
  this repository.
- Differential testing (`vlie-oracle`) runs reference compilers (`javac`
  and `kotlinc`) as black-box tools verifying observable behavior.
- Benchmarks committed to this repository may compare Vlie only against
  open-source tools whose licenses permit benchmarking and
  redistribution.

## Certification and enforcement

Every commit must be signed and include a `Signed-off-by:` trailer
(`git commit -S -s`). By signing off a commit, the author certifies
compliance with both the
[Developer Certificate of Origin](https://developercertificate.org/) and
this clean-room policy.

Maintainers may decline, revert, or remove any contribution whose
provenance is unclear or that appears to conflict with this policy. If
you believe a contribution may violate this policy or raise an
intellectual-property concern, report it privately to the maintainer
using the public contact address on
[the maintainer's GitHub profile](https://github.com/retran), or via the
private reporting channel in [SECURITY.md](SECURITY.md).
