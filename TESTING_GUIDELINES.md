# Testing guidelines

These rules describe Vlie's test layout and compiler-verdict workflow.
See the [Rust testing guide][rust-testing] and
[nextest documentation](https://nexte.st/) for general test mechanics.
The verification tiers are in [WORKFLOW.md](WORKFLOW.md).

## Gold first

Issue #82 sets these rules. Test the observable pipeline behavior a
source file can show with a gold fixture in the tree of the layer that
owns it, because a fixture can carry a compiler verdict. A crate's own
unit tests independently cover the public decisions made for the same
source input, including boundaries and near misses, with small inputs.

- Put a diagnostics fixture in `tests/diagnostics/<lang>/<MM-slug>/`,
  and a layer fixture in `tests/layers/<layer>/<lang>/`, where it
  renders only that layer's dump. Each layer crate runs its tree through
  the one `vlie-gold` entry point, with no source loader of its own.
- Write full, fast, isolated unit tests covering each crate's public
  API, invariants, error paths, and port contracts using shared
  substitutes from `tests/crates/vlie-test-mocks/`. Full unit-test
  coverage is independent of gold fixtures (`REQ-9419`, `REQ-9420`):
  never delete, omit, or convert a unit test solely because a gold
  fixture exercises the same source input.
- Introduce a port trait only at an outside-system boundary (disk,
  network, child processes, clock, store, extension runtime, library
  archive reader, or script host), keep shared substitutes in
  `tests/crates/vlie-test-mocks/`, and verify both the mock and real
  production adapter against shared contract tests.

| Kind            | Location                                                                       |
| --------------- | ------------------------------------------------------------------------------ |
| Gold fixture    | `tests/diagnostics/` or `tests/layers/` at the workspace                       |
| Command gold    | `tests/commands/<subject>/` with the shared command runner                     |
| Unit test       | `tests/crates/<crate>-tests/`                                                  |
| Multi-crate E2E | `tests/crates/vlie-testsuite/` and gold suites                                 |
| Port substitute | `tests/crates/vlie-test-mocks/` with paired mock + real-adapter contract tests |
| Inline snapshot | `expect_test` in the test that owns it                                         |

Keep no `tests/` directories under `crates/` or at root `tests/it/`, and
keep no inline tests or test-only helpers inside `crates/` or root
`src/`. All test crates, test support, mocks, gold harnesses, and meta
suites live under `tests/crates/`. Do not add new multi-crate Rust
integration test files; multi-crate integration belongs in
`vlie-testsuite` and gold fixtures, while every unit test exercises the
public API of its owner. A public production component must have a
reason to exist independently of a test. A test file stays a binary of
its own, and says why in its comment, only when another test in its
process would change its result: it reads process-wide counters, sets a
process-wide hook or policy, has its own global allocator, or runs its
own harness.

Stable CLI integration scenarios use command gold fixtures under
`tests/commands/<subject>/`. Each JSON file records common `files`,
independent `cases`, and optional `scenarios` sharing a sandbox across
ordered invocations. Each case records `args`, `exit`, optional `stdin`,
and output expectations. Streams can specify exact text, line prefixes
with exact line count, complete line membership, required and forbidden
text, absence of diagnostic codes, parsed JSON subsets, or parsed JSON
lines. Empty expected JSON arrays require empty actual arrays. Use
counts, JSON pointer fields, saved-output comparisons, or structured
record membership when the invariant requires more than a subset.
`json_array_string_fields` checks string fields in every member of a
nonempty array. Case-local files can populate the workspace, home, and
configuration roots. Cases can also generate repeated text, serialize
JSON or text with substitutions, supply raw bytes, create hard links,
and prepare a Git repository with isolated Git configuration. Cases can
copy configuration files, remove workspace files, and install fake
executable wrappers. Set `unix_only` for a native Unix wrapper contract.
Mixed text and JSON records can be checked together. File expectations
check presence, absence, text, structured values, or TOML keys.
`unchanged` compares the three trees before and after the command.
`files_exclude` checks forbidden text in those trees. Case `env` values
set or remove environment variables, with inherited daemon, log,
measurement, and color settings cleared by default. `stdout_file`
records output for a later step. The runner substitutes `${workspace}`,
`${home}`, `${config}` and `${version}` in arguments, environment values
and text or JSON string expectations. `${workspace_path:relative/file}`
and the corresponding home and configuration forms join paths natively.
The slash-path workspace form follows the normalized paths in structured
output. Run a named subject with
`cargo test --workspace --test commands -- <subject>`.

The `Gold commands` CI job measures these fixtures separately from the
unit tests. Use unit tests with mocked ports for the decisions behind
these command scenarios. Tests of real process termination or filesystem
races retain their platform contract until a dedicated platform harness
holds it.

## What a fixture states

State each expected diagnostic beside the line it marks, and open a
fixture with `//!` lines for the rest; regeneration never touches
either:

- A caret annotation, `// ^^^ J21006 assign-to-final-local`, marks a
  column on the line above, and `//~^ CODE`, `//~v CODE` or a trailing
  `//~ CODE` marks a line. The word after the code names the rule
  condition the fixture targets. `//! at: CODE@line:column` covers a
  spot no line can carry, and `//! expect: none` states a near miss.
  Each condition a code's theme specification lists needs a fixture that
  targets it (#83).
- `//! release:` or `//! language-version:` sets the level. A
  language-level gate gets a fixture at a level that rejects and a near
  miss at one that accepts.
- `//! kotlin-compiler:` names the kotlinc release that builds a Kotlin
  fixture, such as `2.4.20`, and whose verdict it records. A check that
  depends on that release gets a fixture with an older one.
- `//! verdict:` holds the reference javac or kotlinc verdict, each
  compiler key with its position and a hash of the source.
- `//! from:` names the upstream test a reduced fixture came from. Copy
  none of its text.
- `//! varies:` states what a second fixture for one condition varies. A
  second fixture for one condition states what it varies: its `//!`
  header (release, files, options), its name suffix, or a `//! varies:`
  line. A fixture that varies nothing is deleted.

Declare no type that the JDK or the Kotlin standard library provides,
because javac and kotlinc then can't compile the fixture for a verdict.

Take a fixture's expected diagnostics from a compiler run,
`cargo xtask verdict` or `cargo xtask oracle`, never from reading the
JLS, compiler source or Vlie's own output, because a test that asserts
what the specification seems to say is a bug report dressed as a test.

Fixtures that pass on ordinary input often miss the inputs where Java
and Rust differ. For a rule that reports a column or a range, add a
fixture with a character outside the Basic Multilingual Plane and one
with a `\u` escape, because javac counts UTF-16 units and Rust indexes
bytes. For a rule that folds or compares constants, add a fixture at the
`int` and `long` wraparound boundary, because Java wraps silently where
Rust panics in a debug build.

Give a multi-file fixture only the files its rule reads across, and a
reviewer checks this, because no harness check can: every query reads
the workspace index, so Salsa's dependencies name every file. A file the
diagnostics don't change without is still needed when it is the point of
the test, such as a type in another module that must stay invisible
(REQ-9437).

## Recorded verdicts

CI runs no compiler: it checks Vlie's output against each fixture's
recorded verdict and fails a fixture whose hash or compiler version is
stale. Capture verdicts locally with `cargo xtask verdict <path>`, which
compiles each fixture alone at its stated level with the javac or
kotlinc that `tests/oracle/reference.toml` pins for it and rewrites only
the `//! verdict:` lines. Run it on every fixture you add or edit, and
commit the result with the fixture.

The recorded verdicts are the layer CI runs on every change; a local
`cargo xtask oracle` run compares Vlie with the compiler side by side on
the corpus and on compiler test suites, and catches what no fixture
covers yet.

- When Vlie and javac or kotlinc disagree, classify the difference
  before you change code: a Vlie defect, which you fix; a deliberate
  divergence, which needs the owner's decision recorded in a
  `type:design` GitHub issue and carved out in `project/requirements/`
  and `project/specs/`; or a difference the oracle doesn't measure,
  which needs a named normalization. Never pick the second or the third
  on your own, because labeling a mismatch "intended" narrows Vlie's
  parity with javac one commit at a time.
- Change how the oracle, the verdict check or `check-corpus` pairs,
  maps, filters or normalizes a difference only with a comment beside
  the code that names the normalization and says why it hides no real
  difference, because an unnamed normalization removes a real difference
  from every later report.
- Make a test that needs an external tool, such as javac, `mvn`,
  `gradle`, `JAVA_HOME` or the Kotlin standard library, fail when the
  `CI` environment variable is set and skip only locally, because CI
  installs every tool and a skip there ships with no evidence.
- Write or copy a program that a test runs with `write_executable` or
  `copy_executable` of `vlie-test-support`, never with `std::fs` and
  `set_permissions`. This covers batch files and scripts that an
  interpreter runs, and each rewrite of one. A process that another test
  thread starts holds the writer's descriptor until its exec, and a file
  open for writing can't run (`Text file busy`). Don't retry the start
  instead.

## End-to-end scenarios

A behavior that needs several surfaces on one daemon gets a scenario in
`tests/crates/vlie-tests/tests/it/daemon_e2e.rs`, written with the
harness in `tests/crates/vlie-testsuite` (`EndToEnd`). The harness
writes a workspace, gives it a private runtime directory and so a
`vlied` of its own, and starts the real `vlie` binary as a command, as a
scripted language server client (`LspClient`) and as an MCP client
(`McpClient`). Declare the `EndToEnd` before the clients it starts, so
they end before it stops its daemon. Wait on a protocol message or an
answer, never on a fixed sleep. The platform workflow runs these
scenarios on macOS and Windows, and CI runs them on Linux.

## Names

Name a test by the property it checks, never with a `test_`, `simple_`
or `basic_` prefix, and never by a diagnostic code, because codes are
renumbered. A fixture-driven test uses the fixture's basename.

## What a test asserts

- Before you write a test, state in one sentence the regression it
  catches, and write none if the only answer is "the code changed",
  because a test that restates the implementation fails on every
  refactor and passes on real breakage.
- Give every test an assertion that fails when the property it names
  breaks. An empty test or one that checks a count any input satisfies
  passes whatever the code does.
- Take every expected value from a source independent of the code under
  test: a recorded compiler verdict, a hand-worked example or a rule you
  cite. Never compute it with the function under test or a copy of its
  formula, because a self-computed expectation asserts nothing.
- See every new test, property and fixture fail before you accept it, by
  reverting the fix or breaking the assertion, and check that the
  failure message names the real problem, because a test you never saw
  fail may not test anything.
- Assert the error variant a caller matches on, not its `Display` text,
  because the wording isn't the contract.
- Put the case in a table-driven test's assertion message, such as
  `"input: {input:?}"`, because a failure without it reports only a line
  number.
- Write no test of a derive, rustc or a third-party crate's behavior,
  because their owners test their own contracts.
- Give a test helper or harness function that branches, such as a gold
  normalizer or an oracle key mapper, a test of its own, because it
  decides whether other code is tested.
- Test a type that reads another program's output, such as an LSP client
  message or Maven and Gradle output, against a captured real payload,
  because a round trip of Vlie's own output proves only that the type
  agrees with itself.
- Keep comments in a test true to the code: a comment that says no
  diagnostic is emitted where one is misleads the next reader.
- Read no third-party file in a test, and leave no test `#[ignore]`d for
  an input only a local cache holds. Reduce the case to a hand-written
  fixture.
- Download nothing in a test that builds with Maven: sync offline, and
  add what the build needs to what `mise run maven-test-repository`
  fetches.
- Delete a test helper the moment its last caller goes, and never hide
  one behind `#[allow(dead_code)]`.

## Unit tests per crate

A unit test checks a focused public-API invariant under `REQ-9420`.
Tests live in the owning companion test crate, use the public API, and
substitute shared in-memory ports for outside systems. Gold coverage is
independent of unit coverage. A crate lists the invariants its tests
guard so a reader sees what they cover and why each exists. The list
lives in the crate, next to the code it describes, in a `# Testing`
section of the root module doc: `src/lib.rs`, or `src/main.rs` for a
binary-only crate.

The section holds one table, with one row per invariant:

| Invariant                           | Category (REQ-9420)     | Requirement                      | Test          |
| :---------------------------------- | :---------------------- | :------------------------------- | :------------ |
| Name the property, not the function | The `REQ-9420` category | The governing `REQ-NNNN`, or `—` | The test path |

- **Invariant:** the property the test keeps true, in one sentence.
- **Category:** a `REQ-9420` category, such as incremental
  recomputation, concurrency or cancellation, a property over generated
  input, a pure data structure or algorithm, configuration,
  project-model or command-line parsing, bytecode decoding, a port
  contract or isolated crate boundary using `vlie-test-mocks`, or an
  error path.
- **Requirement:** the `REQ-NNNN` that governs the invariant, or `—`
  when none does.
- **Test:** `tests/crates/<crate>-tests/tests/it/file.rs::name` (or
  shorthand `tests/it/file.rs::name`) for a companion test target,
  `tests/crates/<crate>-tests/src/file.rs::name` for a companion library
  unit test, or a gold tree such as `tests/layers/cst/` when a gold
  fixture guards the invariant.

A worked row, as it reads in a crate's root module doc:

```rust
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The lexer keeps every byte of its input, whatever the input | property over generated input | REQ-8930 | `tests/it/java_lexer_error_recovery_diagnostics.rs::prop_lossless_with_error_any_ascii` |
```

The `crate_testing_docs` meta test in `vlie-testsuite` parses each
crate's table. It fails, naming the crate and the row, when a test cell
names no existing test function or gold directory, and when a crate in
its `REQUIRED` list has no section. Add a crate to `REQUIRED` in the
change that writes its section. Rename a listed test and its row in the
same change.

## Property and incremental tests

- The Java and Kotlin lexers each have a property test asserting that
  their token lengths sum to the input length over arbitrary ASCII
  input: `prop_lossless_with_error_any_ascii` in
  `tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs`
  and `prop_kt_lossless_with_error_any_ascii` in
  `tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs`. The
  parsers keep every byte of any input in their tree
  (`tests/crates/vlie-parser-tests/tests/it/parser_properties.rs`), and
  the class-file reader never panics on arbitrary bytes
  (`tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs`);
  all of them run on CI.
- The standalone workspace in `fuzz/` contains `java_parser`,
  `kotlin_parser`, `class_reader`, `kotlin_library` (the Kotlin metadata
  a library holds outside its classes), `archive_reader`,
  `starlark_source`, `project_files` (`.vlie.toml`, `.editorconfig` and
  the synced model), `extension_manifest`, and `full_pipeline`, which
  runs one Java or Kotlin file through the whole analysis driver
  (REQ-9892). Run any of them locally with
  `cargo +nightly fuzz run <target>`. `fuzz.yml` runs each for an hour
  at night, and no pull request or merge queue run fuzzes.
  [CONTRIBUTING.md](CONTRIBUTING.md#fuzzing) shows how to reproduce a CI
  run with the pinned tools. Land each crash as a property test case or
  a gold fixture before fixing it (#83). A new target gets a matrix
  entry in `fuzz.yml` and seed inputs in
  `crates/tools/vlie-xtask/src/ci/fuzz.rs`, and runs its reader through
  `vlie_fuzz::on_analysis_stack`. A new reader of input that Vlie didn't
  write gets a target, or a seeded property test in its own crate when
  the reader isn't public or a library does the reading.
- A change that adds or widens a memo comes with a test that mutates a
  Salsa input and queries again, because `vlie check` never mutates an
  input and a batch run can't detect a stale result.
- Seed every generator, inject time and randomness, and touch no network
  in a test, and commit each `*.proptest-regressions` file, because a
  test that depends on the machine fails where nobody can reproduce it.

## Running the suite

- Run the tiered local verification loop through `mise run verify-fast`
  (inner loop), `mise run verify` (before each commit), and
  `mise run verify-push` (full local parity before pushing), rather than
  offloading the full test and gold suites to CI. All three coordinate
  CPU jobs and concurrent heavy builds across parallel agents on one
  machine.
- The full test verb comprises `cargo nextest run --workspace`,
  `cargo test --workspace --doc`, `cargo test --workspace --test layers`
  (all eight layer gold trees in one process), and
  `cargo test --workspace --test diagnostics` (all diagnostics,
  pipeline, and `edit::` trials in one process). The diagnostics trial
  of a Java fixture also checks that the reachability walk and the
  control-flow graph agree. `.config/nextest.toml` excludes both
  `diagnostics` and `layers` so each shares one warm JDK/stdlib index
  and bounded stub memo.
- Regenerate a diagnostics gold theme with
  `UPDATE_EXPECT=1 cargo test --workspace --test diagnostics -- <filter>`,
  a layer tree with
  `UPDATE_EXPECT=1 cargo test --workspace --test layers -- <dump>::`
  (for example `cst::`), project golds with
  `UPDATE_EXPECT=1 cargo test --workspace --test meta -- projects::`,
  and the counts with
  `UPDATE_EXPECT=1 cargo test --workspace --test counts`. Use
  `VLIE_GOLD_EDITS=sample|stated|none` when scoping `edit::` trials
  during local iteration; `full` is the default and runs in
  `verify-push`, the merge queue, and the nightly run. A pull request
  runs `stated`.
- Point `KOTLIN_STDLIB` at a kotlin-stdlib jar of the default version
  `tests/oracle/reference.toml` pins before you run the Kotlin gold
  themes, because CI fetches that jar and sets the variable, and without
  it the harness takes whichever stdlib `KOTLIN_HOME`, `kotlinc` on
  `PATH` or a common install root holds
  (`crates/frontend/vlie-binary-archives/src/kotlin_stdlib.rs`). A local
  result matches CI's only with the same jar.
- Every test process gets a new empty `XDG_CONFIG_HOME` before `main`,
  whatever root its caller has, and removes it when it ends.
  `vlie-test-support` does this inside the process, so it also holds for
  a test binary started by hand and a nextest archive. Each test target
  links the crate with `use vlie_test_support as _;` in its root file,
  with `#[cfg(test)]` above it in `src/`, and a documentation example
  that runs hides the same line behind `#`. The `config_isolation` meta
  test names a target that lacks it. A test that needs particular user
  settings gives a child process its own root.
- Run one `cargo test` or `cargo nextest` invocation at a time, because
  they contend for one build lock and target directory.
- When the owner asks for a full local run, or a CI failure needs one to
  reproduce, run it as a background job and act when it finishes. Never
  chain a foreground `while ... sleep` loop after a background job.
- Fix or delete a flaky test the day it flakes, and never rerun it until
  it passes, because one tolerated flake teaches everyone to rerun a
  failure instead of reading it. File its nondeterminism as a bug if you
  can't fix it at once.
- Report a gold, oracle or corpus result as counts with their
  denominator: fixtures or projects compared, paired lines, Vlie-only
  lines and compiler-only lines. Never report a bare "passes" or "0
  false positives", because zero differences over nine inputs isn't
  parity.
- Name every check you skipped, and why, in the report or handoff where
  you name the checks you ran, because a skipped check nobody mentions
  reads as a pass.

## Coverage

CI reports what the unit tests cover and, apart from it, what the gold
fixtures cover (`REQ-9969`, `SPC-0790`). The two are never added up: a
line that only a fixture reaches isn't covered by a unit test. A pull
request shows the changed lines that no unit test reaches. A lower
figure fails nothing, and the report says so at its top. To leave a file
out of the figures, add it to `.config/coverage.toml` with its reason;
test code inside a source file needs no entry.

A test that runs its own coverage measurement gives the child separate
Cargo build, target, and profile directories. Remove the inherited
coverage environment before asking LLVM coverage to set it for the
fixture. A stub that simulates profile output may write only into its
fixture's training directory; its real coverage counters still belong to
the job that runs the test. Never write simulated data to, clean, or
delete the job's raw profiles.

## What a change ships with

| Change                                      | Ships with                                                   |
| ------------------------------------------- | ------------------------------------------------------------ |
| Lexer token rule                            | A unit test and a snapshot test                              |
| Lexer diagnostic                            | A focused lexer diagnostic fixture                           |
| Lexer error recovery                        | A lossless property test and a no-panic test                 |
| Lexer behavior that affects Kotlin          | A token-boundary check against Kotlin compiler behavior      |
| Lexer behavior that affects Java            | Corpus round-trip evidence and gold fixtures for the inputs  |
| `TreeSink` behavior                         | A round-trip test and a targeted event fixture               |
| Diet skip rule                              | A diet-versus-full round-trip test and an `ItemTree` test    |
| Java or Kotlin syntax-analysis check        | A focused fixture for that language that runs that one check |
| `ParentMap` behavior                        | Ancestor-traversal unit tests                                |
| Diagnostic query aggregation                | Sort, deduplication and budget tests                         |
| Parser fix for a corpus conformance failure | A minimal curated test case                                  |

After `mise install`, `mise run gate` passes on a clean checkout, and so
does `mise run test`, the full test verb. The merge queue and the
nightly run execute every test, and a pull request those that its change
selects.

## What a diagnostic and a `quickfix` code action ship with

Every diagnostic follows one strategy, whichever issue adds it, so an
issue names its rule and leaves the rest to this section. The tests of a
code are its condition list: no fixture without a condition, and no
condition without a fixture (REQ-9433). What the list must hold isn't
the author's choice. It follows from the kind of diagnostic (REQ-3435).

| Kind of diagnostic | What it is                                                         | Source of truth                          |
| ------------------ | ------------------------------------------------------------------ | ---------------------------------------- |
| Compiler error     | An error javac or kotlinc reports                                  | The recorded compiler verdict            |
| Compiler warning   | A warning javac or kotlinc reports                                 | The recorded verdict, with its option on |
| Advisory           | A check of the language, the JDK or a library, with no counterpart | The condition in its theme specification |

Each row of a `### Conditions` table has one kind of condition:

| Kind of condition | What its fixture shows                                                            | Error | Warning | Advisory |
| ----------------- | --------------------------------------------------------------------------------- | ----- | ------- | -------- |
| `fires`           | One shape of code the rule reports, one row per branch of the rule                | owed  | owed    | owed     |
| `near-miss`       | The closest code that is correct, one row per exception the rule makes            | owed  | owed    | owed     |
| `unknown`         | A type, symbol or constant the rule reads doesn't resolve, and the rule is silent | owed  | owed    | owed     |
| `gate`            | Each side of a language level or feature that changes the result                  | owed  | owed    | owed     |
| `binary`          | The declaration the rule reads comes from a class file, not from source           | owed  | owed    | owed     |
| `recovery`        | The code after the report is still analyzed, and the fault is reported once       | owed  | -       | -        |
| `configured`      | The code is off, or a setting has another value, and the result changes           | -     | owed    | owed     |
| `suppressed`      | A suppression in the source silences the report, and only there                   | -     | owed    | owed     |

A kind that can't apply gets a row too, with `-` for the condition and
the reason: a rule that reads only tokens has no `unknown` and no
`binary` row to test. An empty place in a list is then a decision and
not an oversight.

Write the list before the code. Take the `fires` and `near-miss` rows
from the compiler's own checker and tests for a compiler diagnostic, and
from the definition of the rule for an advisory. Name the fixture after
the descriptor and the condition, as in
`TypeMismatch_incompatible_initializer.java`. A second fixture for a
condition says what it varies.

Then show the evidence that no fixture gives:

- For a compiler diagnostic, run the oracle on the compiler's own tests
  for its key or name, and classify each difference as "Recorded
  verdicts" says. A name in the counterpart doesn't show that the code
  fires on the compiler's cases.
- For an advisory, run the corpus and give the number of reports and how
  many are defects. It stays off by default unless almost every report
  is a defect (REQ-3429).
- For both, keep the corpus at zero known false positives. When a fact
  is missing, stay silent.

Offer a `quickfix` code action when one edit repairs the code in an
evident way, and record in the theme specification that a code has no
evident repair when it has none. A `quickfix` code action has a list of
its own:

- `repairs`: for each shape the fix handles and each language, the
  source after the edit (REQ-9409). The diagnostic is gone (REQ-9806),
  and no new error appears (REQ-9802).
- `not-offered`: the diagnostic is reported and the edit would be wrong,
  so the fix isn't offered (REQ-3436).
- `keeps`: comments, side effects and evaluation order in the replaced
  code survive, and the edit adds the imports it needs.
- `gate`: the fix writes nothing that the file's language level rejects.

A code action with no diagnostic behind it owes the same list, and its
`repairs` rows name the selection that offers it.

## Gold files and baselines

A diagnostics gold holds `## Source` and `## Diagnostics` only, each
range shown as `line:column..line:column` with a `related` line per
related location, because a reviewer then reads a diagnostics change
without a token or tree diff around it. A layer gold,
`Name.<lang>.<dump>.gold` in `tests/layers/<layer>/<lang>/`, holds
`## Source` and that one layer's dump. `tests/diagnostics/README.md`
shows both.

- Inspect the diff before you regenerate a snapshot or gold file.
- Regeneration with `UPDATE_EXPECT=1` writes only the `.gold` sidecars
  and never a fixture's `//!` header, and a fixture whose diagnostics
  contradict its header still fails, so a regression can't bless itself.
- If a regenerated gold file changes its `## Diagnostics` block, justify
  the difference as a fix or a behavior change.
- If a change alters a layer's output, regenerate that layer's tree with
  the combined `layers` binary filtered by dump name, such as
  `UPDATE_EXPECT=1 cargo test --workspace --test layers -- cst::`.
- Read the diagnostics of a new or regenerated `check-corpus` baseline
  before you commit it, and commit a baseline update on its own, apart
  from the fix that moved the counts.
- Never write a regression into a baseline.
- Establish a project's run-to-run spread before you claim a
  diagnostic-count change on it.
- Land a change to the `check-corpus` harness only after a run on one
  commit, before and after the change, shows identical stdout, stderr
  and exit code.

## Performance figures

- State the build profile, `release` or `dist`, of every quoted
  benchmark figure.
- State whether a quoted `vlie check` phase timing was cold or warm,
  because stub decode on hikaricp is 35% of analysis cold and 8% warm.
- Never quote a timing from an `alloc-stats` build, because the counters
  cost about 2.7%.
- Add a counter before you reach for a timer or a profiler, descending
  project, file, body, call site, then counter.
- Add a benchmark to the `vlie-bench` crate when measuring speed. Run
  benchmark commands by hand. CI, nightly and release preparation and
  build check correct answers, memory and counted work. They do not
  measure speed. The separate benchmark run is tracked by #4142.
- A test checks event order, counters or a controlled clock instead of
  elapsed time. A generous timeout is a hang guard only. Behavioral time
  limits (lock waits and script deadlines) remain part of the API
  contract.
- CI aims for jobs of ten minutes, with the main build exempt. The final
  report names jobs above that target and their longest step. A missed
  target never fails or cancels a job.
- If a performance change alters documented behavior, update the
  specification in the same pull request.

## Fixing a defect

1. Trace the defect to the mechanism that produced it, and name the
   broken invariant and its owner, before you write fix code.
2. Check the expected behavior against a real `javac` or `kotlinc` run
   with `cargo xtask oracle <file-or-dir>`, which compares both
   compilers' errors and warnings with `vlie check` line by line and
   flags a line where the compiler warns and Vlie reports an error. Pass
   `--isolate` for inputs written to compile alone, so each gets its own
   project. The oracle maps compiler keys to Vlie codes from each
   descriptor's `counterpart` in
   `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`, so record a
   missing pairing there; the report's `unmapped_keys` lists the keys no
   descriptor names yet. Read public open-source compiler source only to
   understand behavior: Vlie never copies, ports, or translates `javac`
   or `kotlinc` code (see [CLEAN_ROOM.md](CLEAN_ROOM.md)).
3. Write a regression test that fails without the fix, for the stated
   reason. A redesign lands with a test that failed before the rewrite,
   plus a passing regression suite and corpus check.
4. Fix the function, pass or data structure that owns the invariant, not
   the call site where the symptom appeared. If one wrong assumption
   appears at several call sites, fix the shared mechanism and sweep
   every site.
5. Cite the JLS or Kotlin rule the change implements in a code comment.
   Where Vlie follows javac or kotlinc on behavior that departs from the
   rule or looks wrong, such as an odd position, a cascade or a key
   reported at an unexpected stage, say so in the comment and name the
   fixture whose verdict pins it, because a comment that cites only the
   JLS invites the next editor to "correct" the behavior toward the
   specification.

Further rules:

- When one change both restructures a mechanism and changes what it
  reports, show the restructuring alone leaving the gold suite and the
  project's corpus counts unchanged before you apply the behavior
  change, because a mixed change leaves every delta ambiguous between
  the fix and a regression.
- Before you delete a function or a path as dead, show it has no callers
  with rust-analyzer's references or incoming calls, and say so in the
  commit body, because a path that looks dead is sometimes the one a
  Kotlin or LSP caller still reaches.

- Delete an obsolete code path. A compatibility shim keeps both alive.
- If the correct fix needs a decision the record doesn't make, make the
  decision before the fix lands.
- Never key a false-positive fix on a particular name, project, library
  or syntactic pattern. Key it on the rule being enforced.
- If a change deliberately ships a narrower fix, a suppression or a
  guard that masks a wrong value, say so in the commit and link an issue
  naming the real fix. Deferred work links an issue or states its
  blocker.
- Remove debugging `eprintln!("[TRACE ...]")` statements before you
  commit.

## Fixing corpus false positives

The false-positive tolerance is 0, and a false positive is fixed in the
analyzer rather than pinned. Run `check-corpus` locally to find defects,
and add a regression test for each one, because the test then protects
the fix on CI. Download corpus projects and compiler test suites to the
local cache only, and commit no third-party code, test code included:
write each regression fixture by hand as a minimal reproduction. Find
false negatives with `cargo xtask oracle --kotlin-testdata <dir>` over
the cached Kotlin compiler tests.

- Take projects one at a time, smallest source-file count first, and
  stay on a project until its false positives are fixed or deferred with
  a linked issue.
- Measure one project with `--no-cache`.
- Reproduce in a scratch project with its own `.vlie/project.json`, not
  a bare directory.
- Trace the predicate that gates the diagnostic, not the machinery
  upstream of it. Use a debug build and, once the cause sits in one
  pass, a crate-level unit test in place of the full CLI.
- Fix a regression that bundle verification finds inside the bundle.
  Revert a scenario only if its fix needs a decision nobody has made.
- Run workspace-wide Clippy once the project's scenarios are fixed, then
  push the bundle so CI runs the workspace suite on it.
- Land one fix commit per project. Its body names each root cause with
  its JLS rule and the measured before and after count on the project.
- Dismiss a corpus delta as noise only after you rerun the same check
  several times and file the nondeterminism as its own bug.
- Stop after each project and report. Start a full `check-corpus` run or
  a baseline update only on the owner's request.

[rust-testing]: https://doc.rust-lang.org/book/ch11-00-testing.html

## Milestone mutation and coverage report

After the last code change of each milestone and before its release,
start **Check: Mutation** (`mutation.yml`) by hand on that commit.
Supply comma-separated production package names and their companion test
packages. For example, mutate `vlie-inference-bodies` with
`vlie-inference-tests`, or `vlie-xtask-core` with
`vlie-xtask-core-tests`. Use the separate test package explicitly so
mutants are judged by the tests of the owning crate. The workflow's
selection step refuses unknown, duplicate, empty, or uncovered package
names. It also refuses fixture executables that nextest cannot build for
each mutation, including binaries owned by another package. The tests
must use the current mutated build instead of executing a stale binary.
It installs the selected companion packages' declared test tools and
expands the lists into individual package arguments. The workflow runs
`cargo mutants` with the pinned tool, nextest, and Cargo's locked
resolution, in its disposable checkout. A surviving mutant fails the
mutation run but does not gate a pull request, merge queue or release.
Download its `mutation-report` artifact, including `outcomes.json`,
`missed.txt`, and the scenario logs. Large subjects can use separate
workflow runs against the same commit.

Coverage is measured by `coverage.yml` during CI. Use the
`coverage-report` artifact of the full run on the same commit, with the
unit-test figures and uncovered source branches grouped by crate. Gold
coverage is a separate report. A manual coverage rerun uses **Check:
Coverage** with `mode: full` and `standalone: true` when the exact
commit lacks the report.

Post one comment for the milestone in
[Mutation and coverage reports](https://github.com/vlie-dev/vlie/issues/4253).
Record the commit, the workflow runs and artifact names, the surviving
mutants and uncovered branches by crate, and links to issues for
findings that need work. The requirement's verifier reviews that
comment. Do not run the full mutation or coverage measurement locally or
as a pull request or merge-queue mutation job. Coverage used by required
CI tests continues under REQ-9969.
