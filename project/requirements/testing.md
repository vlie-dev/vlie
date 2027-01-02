---
artifact: requirements
topic: testing
revised: 2027-01-01
---

# Testing requirements

## REQ-0707

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: agent

Verification against the corpus MUST use release builds of the analyzer.

## REQ-3509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a parser or semantic analyzer meets a local error, it MUST emit an
error node, record the diagnostic, and return partial results rather
than stop.

## REQ-3513

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A type that reaches a Salsa query, a Salsa input, or the database struct
MUST NOT contain `Rc`, `RefCell`, or `Cell`.

## REQ-3516

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

The temporary file of a write-then-rename MUST be named with the process
id and a per-process counter, never derived from the target path alone,
so two concurrent writers of one entry never share a temporary file.

## REQ-3517

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

A cache directory's destructive validation (version-marker check and
wipe) MUST run once per process under a lock, not on every read and
write.

## REQ-3526

- class: functional
- status: approved
- revised: 2026-12-20
- verification: judgement
- verifier: person
- tests: [crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs]

A change to the stored layout of either a class stub or an archive index
MUST bump the shared `CACHE_FORMAT_VERSION` and update its wire snapshot
in the same change.

## REQ-3605

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/it/sync_models.rs,
  tests/crates/vlie-gold-tests/tests/it/sync_model.rs,
  tests/sync-models/bazel-basic/, tests/sync-models/gradle-basic/,
  tests/sync-models/maven-reactor/]

Every gold file MUST start with `## Source` and follow it with the
pipeline sections in a fixed order, containing only the sections the
fixture exercises.

## REQ-3607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a fixture embeds several files with `// ===== file: <name> =====`
markers, the harness MUST analyze the last embedded file and register
every earlier file in the same workspace as cross-file context.

## REQ-3611

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The diagnostics gold harness MUST discover fixtures by walking
`tests/diagnostics/`, so adding a test requires only a fixture file and
a regenerated gold, and no test function.

## REQ-3612

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A gold file's `## Diagnostics` block MUST come from the
`vlie_analysis::all_diagnostics` entry point, so flow and semantic
diagnostics appear in it.

## REQ-6783

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

A fixture whose header states `//! module-source-path: none` MUST
compile, in the verdict command, every embedded file in one javac run
without a module source path, and in the gold harness as one compilation
with no file placed on a module source path, because a rule of javac's
single-module mode, such as `too.many.modules`, has no fixture
otherwise.

## REQ-6784

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

A fixture's files named `modulepath/<jar>/...` MUST compile into
`<jar>.jar`, an explicit module when they hold
`modulepath/<jar>/module-info.java` and an automatic one otherwise,
which the verdict command puts on javac's module path and the gold
harness on the classpath, and neither compiles them as the fixture's own
sources, because a rule over a module from a JAR, such as
`requires.automatic`, has no fixture otherwise.

## REQ-7852

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Corpus triage MUST NOT treat a diagnostic on a file listed as an
intentionally invalid OpenJDK test source as a false positive.

This exclusion keys on the listed source file rather than on the
specific diagnostic code reported, because intentionally invalid
compiler test fixtures are expected to produce diagnostics regardless of
diagnostic code numbering.

## REQ-7908

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-xtask-tests/tests/xtask_contracts/prepare_env.rs]

CI SHOULD pin the Kotlin stdlib version through `$KOTLIN_STDLIB` when
byte-stable gold output matters.

## REQ-7914

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A gold fixture MUST be able to hold several source files, in Java,
Kotlin, or both, and analyze them as one project.

## REQ-8930

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs,
  tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs]

Property tests MUST verify for every lexer that arbitrary UTF-8 input
lexes losslessly, without empty tokens, and without panics.

## REQ-8931

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-gold-tests/tests/it/module_path_and_layers.rs,
  tests/layers/lexer/]

Lexer snapshots MUST use the aligned, diffable line format
`KIND  LEN  "text"` and be checked together with the lossless invariant
in one call.

## REQ-8933

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

The lexer SHOULD lex a 1 MB file in under 5 ms.

## REQ-8934

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/counts.rs]

When a pull request changes how many files the lexers read or how many
tokens they produce on the counting fixture, CI MUST fail until the
recorded counts change with it. A wall-clock regression of more than 5%
against a stored baseline is a local goal, measured with
`cargo xtask bench`.

## REQ-8935

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-xtask-tests/tests/xtask_contracts/fuzz.rs,
  fuzz/fuzz_targets/java_parser.rs,
  tests/crates/vlie-xtask-tests/tests/it/fuzz_workflow.rs,
  fuzz/fuzz_targets/kotlin_parser.rs]

Every lexer SHOULD have a fuzz target that asserts the lossless
invariant, runs crash-free for at least one hour, and runs nightly in
CI.

## REQ-8936

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/it/cli.rs]

One `cargo xtask corpus` command MUST drive every conformance check,
with one manifest format across languages, shared corpus download and
cache management, and a uniform `mise run corpus-check-path`.

## REQ-8938

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

When `corpus check` finds a round-trip or structural failure in a unit,
the harness SHOULD save the unit's source, the text its tree
reconstructs, and the failure messages to a failures directory for local
investigation.

## REQ-8939

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

Class-stub tests MUST cover hermetic Java and Kotlin fixture JARs and at
least three real Kotlin JARs, parsing at least ten classes per JAR and
skipping a real JAR that is absent only outside continuous integration,
which MUST provision each real JAR and fail a test that finds it absent.

## REQ-8940

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

A fixture whose bytes carry meaning, such as a bare carriage return,
MUST be marked binary in `.gitattributes` together with its gold file,
so the test runs unignored on every platform.

## REQ-8941

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

The Kotlin corpus diagnostics sweep MUST skip, or parse only the first
Kotlin section of, a multi-file test file with `// FILE:` sections in
Java or JavaScript, so its counts reflect genuine parser issues only.

## REQ-8942

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/sync_models.rs,
  tests/crates/vlie-gold-tests/tests/it/sync_model.rs,
  tests/sync-models/bazel-basic/, tests/sync-models/gradle-basic/,
  tests/sync-models/maven-reactor/]

Every crate with gold tests MUST use one documented gold format and the
workspace-level `tests/` fixture layout, with shared helpers in one
crate.

## REQ-8943

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/projects.rs]

The test suite MUST include multi-file gold projects covering Java and
Kotlin interop, inherited members, cross-file imports, and mixed
diagnostics, regenerated with `UPDATE_EXPECT=1`.

## REQ-8960

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-bench-harness/src/compare.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/comparison_api.rs,
  tests/crates/vlie-bench-tests/tests/bench_api.rs]

When a cold benchmark result is faster than the warm one or lands within
the warm spread, `cargo xtask bench check` MUST warn loudly rather than
report it as a number.

## REQ-8973

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: evaluation

The release pipeline SHOULD build with profile-guided optimization and
BOLT, and schedule analysis from persisted measured per-body cost.

Profile-guided optimization and BOLT are off for now, and #3896 turns
them on again. The schedule by measured cost is in use.

## REQ-9401

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

The CI workflow that runs on every pull request MUST NOT depend on
downloading corpus projects over the network.

## REQ-9403

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every diagnostics fixture MUST state in its source each code it expects
with the line and column where that code's range starts, or state that
it expects no diagnostic.

A gold file records what Vlie emitted on its last regeneration, so only
a statement written by a person can show that a code stayed silent where
it should fire.

## REQ-9404

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When Vlie's diagnostics on a fixture differ from the codes and positions
the fixture states, the diagnostics harness MUST fail that fixture,
regardless of what its gold file records.

Checking only that Vlie matches its own gold file allows broken fixtures
to pass silently when Vlie fails to emit the expected diagnostic at the
stated position.

## REQ-9405

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-gold-tests/tests/it/layer_and_worker.rs]

Gold regeneration MUST NOT write a fixture's stated expectations or its
recorded verdict.

A regeneration that could rewrite them would bless a regression in one
command, so a regenerated gold that contradicts either has to fail.

## REQ-9406

- class: functional
- status: approved
- revised: 2026-12-29
- verification: static
- tests: [tests/crates/vlie-gold-tests/tests/it/layer_and_worker.rs,
  tests/crates/vlie-testsuite/tests/it/gold_sidecars.rs]

A diagnostics gold file MUST record only the fixture's source, its
diagnostics with line and column ranges, and the source after applying
each `quickfix` code action's `WorkspaceEdit`. The source portion MUST
preserve the fixture's line endings.

Excluding token streams and syntax trees from diagnostics gold files
prevents unrelated parser or tree changes from rewriting most gold files
and obscuring diagnostic diffs during review.

## REQ-9407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A layer's dump MUST appear only in the gold tree of the layer that owns
it, where each fixture renders that one layer's dump alone.

A defect then fails in the tree of the crate that owns it, and a change
to one layer's output rewrites only that layer's golds.

## REQ-9408

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The gold harness MUST fail every fixture with a diagnostic whose range
starts on whitespace or a comment.

A diagnostic range anchored on leading whitespace or a comment—such as
`J21006` starting on the space before an identifier in `" x = 2"`—is
inaccurate and easy to miss when reviewing raw byte ranges.

## REQ-9409

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every `quickfix` code action offered for a diagnostic MUST have a
fixture whose gold file shows the source after applying the CodeAction's
WorkspaceEdit.

Rendering the post-edit source in the gold file ensures that a malformed
or misaligned TextEdit cannot ship undetected.

## REQ-9410

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs]

When a fixture applies a `quickfix` code action's `WorkspaceEdit`, Vlie
MUST NOT report the diagnostic code that offered the CodeAction at the
edited position in the resulting source.

A `quickfix` code action that leaves its own diagnostic in place fixes
nothing, and only analyzing the edited source shows it.

## REQ-9411

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A fixture MUST count toward a diagnostic code's fixture coverage only
when the fixture explicitly states that code in its expectation.

This prevents a diagnostic emitted only as an incidental cascade from
being counted as intentional test coverage for that code.

## REQ-9412

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/coverage.rs]

Each implemented diagnostic code MUST have at least one near-miss
fixture that the reference compiler accepts and that states it expects
no diagnostic of that code.

Three positive fixtures show that a code fires; only a near miss shows
that it stays silent where the rule doesn't apply, which is where a
false positive comes from.

## REQ-9414

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every language-level gate MUST have a fixture at a language level that
rejects the feature and a near-miss fixture at a level that accepts it.

A gate is a boundary between two levels, so a test on one side alone
can't tell a gate at the wrong level from a correct one.

## REQ-9415

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every suppressible diagnostic code MUST have a fixture that suppresses
it.

Requiring an explicit suppression fixture per suppressible code verifies
that suppression actually silences each diagnostic rather than leaving
suppression untested.

## REQ-9416

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A fixture in the valid-program tree `tests/pipeline/` MUST NOT receive a
diagnostic of severity Error.

Allowing error diagnostics in `tests/pipeline/` undermines the suite's
role as proof that Vlie accepts valid programs without false-positive
errors.

## REQ-9417

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A fixture MUST NOT declare a type that the reference compiler's JDK or
Kotlin standard library provides.

A fixture that declares `package java.lang` or another standard-library
package cannot be compiled by `javac` as it stands, so it can never
receive a recorded compiler verdict.

## REQ-9418

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: judgement
- verifier: person

A property of the complete compiler or service pipeline that a source
file can show MUST be tested by a gold fixture in the gold tree of the
layer that owns it. Its crate-level unit tests remain independent. The
owning crate MUST also have focused unit tests for its own decisions
under REQ-9419 and REQ-9420.

One form per layer lets a fixture receive a compiler verdict, which a
source held in a Rust string can't, and lets a catalog row land as one
file.

## REQ-9419

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/frontend_decisions.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-formatter-tests/tests/it/splice.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs,
  tests/crates/vlie-inference-call-completion-tests/src/branches.rs,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/crates/vlie-inference-call-completion-tests/src/suspension.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/constants.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/getters.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/receiver_substitution.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/equality.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/loop_control_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions_kotlin.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_facts.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_references.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/sam_conversions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_declarations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_invocations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_references.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/text_block.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/recovery_public.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/freshness_public.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs,
  tests/crates/vlie-sync-inputs-tests/tests/hashes.rs,
  tests/crates/vlie-sync-inputs-tests/tests/freshness.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs,
  tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/template.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/nested_builds.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness/settings.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/capture_mode.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/storage.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_ownership.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/jdk.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_pom.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_merge.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/flight.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/fingerprint.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/impact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/artifact_tests.rs,
  tests/crates/vlie-project-model-tests/tests/kotlin_schema.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_trust_path_helpers.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/path_map.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_shapes.rs]

Full unit-test coverage is independent of gold fixtures: contributors
MUST NOT delete, omit, or convert a unit test solely because a gold
fixture exercises the same source input.

Gold fixtures verify end-to-end diagnostics and layer dumps against
recorded compiler verdicts, while unit tests verify each crate's own
public contract, boundary conditions, and port substitutes directly and
fast in isolation.

## REQ-9420

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/frontend_decisions.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-formatter-tests/tests/it/splice.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/flow_match.rs,
  tests/crates/vlie-inference-call-completion-tests/src/branches.rs,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/crates/vlie-inference-call-completion-tests/src/suspension.rs,
  tests/crates/vlie-inference-call-completion-tests/src/targets.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/constants.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/getters.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/contract_returns/receiver_substitution.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/equality.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/loop_control_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_conditions/equality_cases.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/refinements_facts.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_application/receiver_stability.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/smart_cast_invalidation/captured_flow.rs,
  tests/crates/vlie-inference-flow-attribution-tests/src/when_facts.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/coercions_kotlin.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_facts.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/lowering_references.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/sam_conversions.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_declarations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_invocations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_references.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_shapes.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/path_map.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_trust_path_helpers.rs,
  tests/crates/vlie-project-model-tests/tests/kotlin_schema.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/artifact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/impact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_collection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_collect.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_exchange.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/fingerprint.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/flight.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_merge.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_paths.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/template.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/wire_pom.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/jdk.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_ownership.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/storage.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/capture_mode.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness/settings.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/nested_builds.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/template.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs,
  tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs,
  tests/crates/vlie-sync-inputs-tests/tests/freshness.rs,
  tests/crates/vlie-sync-inputs-tests/tests/hashes.rs,
  tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/freshness_public.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/recovery_public.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/text_block.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/class_recovery.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/when.rs,
  tests/crates/vlie-test-mocks-tests/tests/it/ports.rs,
  tests/crates/vlie-xtask-core-tests/tests/filesystem_helpers.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/main.rs,
  tests/crates/vlie-xtask-editor-checks-tests/tests/editor_checks_api.rs,
  tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts_api.rs,
  tests/crates/vlie-xtask-test-stores-tests/tests/test_stores_api.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts_api.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts_api.rs]

Every crate MUST have focused unit tests in its companion test crate
under `tests/crates/`, calling the public API and covering each
reachable branch, boundary, and error path. These tests cover its public
API, invariants, incremental recomputation, concurrency or cancellation,
generated-input properties, pure algorithms, parsing or configuration,
bytecode decoding, error paths, and port contracts using shared
substitutes from `tests/crates/vlie-test-mocks/` without relying on live
disks, processes, or servers. Test-only production exports MUST NOT be
added.

Independent crate-level unit tests catch regressions immediately at the
owning crate boundary and keep every port contract verifiable without
running the full analysis stack.

## REQ-9421

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Each layer crate MUST run its gold tree through the single shared
`vlie-gold` entry point, with no source loader or database setup of its
own.

Centralizing database setup and source loading in `vlie-gold` prevents
per-crate divergence and eliminates duplicated or unused gold test
helpers.

## REQ-9422

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every change that adds or widens a memoized query MUST ship with a test
that mutates a Salsa input and asserts which queries recompute.

Batch runs such as `vlie check` and gold fixtures never mutate an input,
so only a dedicated mutation test can detect stale cached results or
over-invalidation.

## REQ-9423

- class: functional
- status: approved
- revised: 2026-12-27
- verification: static
- tests: [tests/crates/vlie-fixtures-tests/tests/it/fixture.rs,
  tests/crates/vlie-fixtures-tests/tests/it/fixture_archives.rs,
  tests/crates/vlie-fixtures-tests/tests/it/inferred_types.rs,
  tests/crates/vlie-fixtures-tests/tests/it/inferred_types_compact.rs,
  tests/crates/vlie-fixtures-tests/tests/it/inferred_types_compact_errors.rs,
  tests/crates/vlie-fixtures-tests/tests/it/verdict.rs,
  tests/crates/vlie-fixtures-tests/tests/it/verdict_encoding.rs,
  tests/crates/vlie-gold-tests/tests/it/type_records.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/verdict.rs,
  tests/crates/vlie-oracle-tests/tests/it/verdict_public.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_declarations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_invocations.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_references.rs,
  tests/crates/vlie-inference-lowering-facts-tests/src/type_records_shapes.rs,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

Every diagnostics fixture whose embedded files are all Java MUST carry,
as committed data, the verdict of the reference `javac` version on it,
recording each compiler diagnostic key and its position. A mixed fixture
ending in Java with an explicit `kotlin-module-name:` MUST carry a javac
verdict obtained against the Kotlin classes compiled with that module
name, the fixture's Kotlin language version and its Kotlin compiler
options. Other mixed fixtures do not require a javac verdict.

A verdict is committed data: captured once where a reference compiler
runs, it lets CI compare Vlie against the compiler's output on every run
without requiring a compiler installation in CI.

Every diagnostics fixture with a reference verdict and every types-layer
fixture MUST also carry the compiler-attributed type observations for
its source files, with the compiler versions and fixture-input hash. The
type comparison MUST match semantic structures at source ranges,
including missing and extra entries. An existing difference requires its
exact observations, cause and tracking issue; the harness MUST report
new or resolved differences and reject missing or stale type records
with the renewal command.

## REQ-9424

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-gold-tests/tests/it/agreement.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

CI MUST check Vlie's diagnostics on every fixture against its recorded
verdict without running javac, kotlinc, the oracle or the corpus check.

The owner ruled on 2026-11-07 that conformance tools run only locally,
and a compile of every fixture on each pull request would add a JDK and
kotlinc install to CI.

## REQ-9425

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-fixtures-tests/tests/it/reference.rs,
  tests/crates/vlie-fixtures-tests/tests/it/verdict.rs,
  tests/crates/vlie-fixtures-tests/tests/it/verdict_encoding.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/verdict.rs,
  tests/crates/vlie-oracle-tests/tests/it/verdict_public.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a fixture's recorded verdict was captured from a different source
or from a compiler version other than the reference version for its
target, its Kotlin language version or the Kotlin release it names, CI
MUST fail that fixture and name the command that re-verifies it.

A verdict is only as current as its last local capture, so this check
keeps an edited fixture, or a fixture after a compiler upgrade, from
landing with an old verdict.

## REQ-9426

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The verdict command and the oracle MUST compile each fixture at the
language level the fixture states, honoring `// options:` directives and
`--release` flags.

Ignoring fixture-specified language levels leaves language-level gates
untested against `javac`.

## REQ-9427

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The verdict command and the oracle MUST compile each fixture alone, with
no other fixture on the compiler's source path.

A compiler that sees two fixtures together can resolve a name in one
from the other, and the recorded verdict then belongs to neither.

## REQ-9428

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/keymap.rs,
  tests/crates/vlie-gold-tests/tests/it/agreement.rs,
  crates/base/vlie-diagnostics/src/diagnostics/keymap.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

The committed map from reference compiler keys to Vlie diagnostic codes
MUST hold every compiler key that any recorded verdict carries, or name
the key as outside the comparison with the reason that it says nothing
of the source.

Without complete key coverage in the committed map, CI cannot compare
recorded compiler verdicts against Vlie's emitted diagnostic codes.

## REQ-9429

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The committed compiler-key map MUST support mapping a single compiler
key to different Vlie diagnostic codes discriminated by message fragment
or symbol kind.

Some `javac` diagnostic keys correspond to multiple distinct Vlie codes
depending on the message text or referenced symbol kind, which a flat
key-to-list map cannot disambiguate.

## REQ-9430

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every oracle or corpus disagreement that a fix closes MUST land with the
fix as a hand-written minimal fixture that carries a recorded verdict
and names the upstream source it was reduced from.

The conformance tools never run on CI, so the fixture is what protects
the fix there, and the repository takes no third-party text, so the
fixture names its upstream source and copies none of it.

## REQ-9431

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: static
- tests: [tests/crates/vlie-gold-tests/tests/it/layer_and_worker.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

CI's test jobs MUST report a hung test by name and use a generous hang
guard, independently for each nextest test and each gold trial. The
trial of a Java diagnostics fixture includes its reachability agreement
check. A duration is no speed verdict. Tests MUST check answers, order,
counted work or a controlled clock. Performance targets are evaluated
only in the separate benchmark run (#4142).

## REQ-9432

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every change that moves fixtures into the layer gold trees MUST report
the wall time of the gold suites before and after it.

Nobody has timed the gold suite, so without both figures a slower CI
can't be traced to the move or cleared of it.

## REQ-9433

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/coverage.rs]

Each condition an implemented diagnostic's specification lists for its
rule, such as a trigger shape, a boundary, a gate side, a declaration
source, a suppression, or a recovery path, MUST have at least one
fixture that explicitly targets it.

A fixed fixture count per diagnostic code measures file quantity rather
than rule coverage and leaves edge cases, negative gates, and recovery
paths untested.

## REQ-9434

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Each positive diagnostics fixture MUST name the one listed condition it
targets.

One Vlie code often covers several compiler conditions, so a fixture
that names only its code can't show which condition it tests, and a
cascade it produces can't be told from its target.

## REQ-9435

- class: functional
- status: approved
- revised: 2026-12-29
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/coverage.rs,
  tests/diagnostics/kotlin/04-visibility-and-access/ExposedVisibility_public_binary_type.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_private_binary_type.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InaccessibleType_private_binary_value.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_binary_import.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_public_binary_import.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloads_jdk_parameter_signature.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_binary_imported_leaf_identity.kt,
  tests/diagnostics/kotlin/06-resolution/EnumEntryAsType_binary_entry.kt,
  tests/diagnostics/kotlin/06-resolution/NestedClassViaInstance_binary_class_qualifier.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_binary-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AbstractMemberAccessedDirectly_direct-abstract-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_binary-concrete-candidate.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_class-and-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_binary-inherited-member.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_outer-member-from-nested.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_shadowing-method-type-parameter.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-bytecode-module-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-bytecode-package-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-source-module-null-marked.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-source-package-null-marked.kt,
  tests/diagnostics/kotlin/24-initialization-and-construction/SupertypeInitializedWithoutPrimaryConstructor_binary_supertype.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_binary_inline.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_binary_return.kt]

A diagnostic whose rule reads a declaration MUST have a fixture with
that declaration in source and one with it in a jar or the JDK.

The source audit found rules that work for source types and stay silent
for library types, such as `J13008` on `class P implements Runnable {}`,
and a fixture that declares its types in source never reaches that path.

## REQ-9436

- class: functional
- status: approved
- revised: 2026-12-29
- verification: static
- tests:
  [tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_feature_disabled.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/BreakContinueInInlineLambdaBelowMinVersion_inline_continue_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/CollectionLiteralNotEnabled_collection_literal_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/CollectionLiteralNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/ContextReceiverBelowMinVersion_named_context_parameters_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_contract_clause_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/ContractSyntaxNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/ExplicitBackingFieldBelowMinVersion_backing_field_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/LocalTypeAliasNotEnabled_feature_enabled.kt,
  tests/diagnostics/kotlin/27-version-gates/LocalTypeAliasNotEnabled_local_type_alias_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_multi_dollar_interpolation_below_2_2.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_full_form_local_val.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_stable_at_25.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_stable_at_25_source_at_24.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_nested_type_alias_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_at_stable.kt,
  tests/diagnostics/kotlin/27-version-gates/WhenGuardBelowMinVersion_when_guard_without_opt_in.kt]

A diagnostic gated on a release or language level MUST have a fixture
below the gate and one at it, each stating what the reference compiler
reports at that level.

A release matrix distinguishes version gates from rules that apply at
every level, such as the prohibition on `abstract strictfp` methods.

## REQ-9437

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Each diagnostics fixture MUST be analyzed in a project of its own that
holds only the files its rule reads across.

A fixture that shares a project changes what every other fixture
resolves: seven of the eight false errors the source audit traced came
from one input resolving a type another input declared.

A reviewer judges which files a rule reads across, because no check can:
every query reads the workspace index, so Salsa's dependencies name
every file, and a file whose removal changes nothing is exactly the one
a negative test needs, such as a type in another module that must stay
invisible.

## REQ-9438

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A diagnostic that emits a recovery value MUST have a fixture that states
every diagnostic its one fault produces.

A fixture that checks only that its code fires passes when the fault
also cascades: Vlie reports every class on an inheritance cycle where
javac reports the cycle once.

## REQ-9439

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A fixture MUST state each expected diagnostic beside the line it marks,
falling back to a numeric position only where no line of the fixture can
carry the statement.

A position counted from the top of the file moves whenever a line is
added above it, while a statement beside its line moves with it; rustc,
kotlinc and rust-analyzer all state expectations where they occur.

## REQ-9440

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/it/coverage.rs]

CI MUST fail, naming both the diagnostic code and the uncovered
condition, whenever an implemented diagnostic has a listed rule
condition that no fixture targets.

Automated enforcement prevents coverage lists from drifting out of sync
with the fixture suite as rules and diagnostics evolve.

## REQ-9441

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs]

The lexers, the parsers and the class-file reader MUST each have
property tests on CI over generated input, for these invariants: the
lexers and parsers lose no text and never panic, an incremental reparse
equals a full parse, and the class-file reader never panics.

An example fixture tests an input someone thought of, and these
invariants fail on inputs nobody thought of.

## REQ-9442

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs,
  tests/crates/vlie-xtask-tests/tests/it/fuzz_workflow.rs]

The lexers, the parsers and the class-file reader MUST each have a fuzz
target that a developer can run locally, with every crash it finds kept
as a regression fixture or unit test.

Arbitrary bytes reach these readers from user files and jars, and a fuzz
run finds the panics and hangs that generated well-formed input doesn't.

## REQ-9443

- class: non-functional
- status: approved
- revised: 2027-01-01
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-xtask-tests/tests/it/workflow_rules/ci_contracts.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/mutation.rs]

A mutation run over the inference, flow and resolution crates and the
other crates selected for the milestone MUST be reported once per
milestone after its last code change and before release. The manually
started mutation workflow runs named crates and their companion tests
outside every CI gate. The report goes in the Mutation and coverage
reports tracking issue and lists surviving mutants and uncovered
branches by crate.

A surviving mutant shows a check that checks nothing, but the run takes
too long and judges too coarsely to fail a pull request. `REQ-9969`
states how coverage is reported.

## REQ-9969

- class: functional
- status: approved
- revised: 2027-01-01
- verification: behavioural
- tests: [tests/crates/vlie-xtask-core-tests/tests/it/report_api.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/report_api/comparison.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/report_api/sections.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/report_publication.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/coverage_combine.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/coverage_measure.rs,
  tests/crates/vlie-xtask-tests/tests/it/coverage_plan_api.rs,
  tests/crates/vlie-xtask-tests/tests/it/workflow_rules/ci_contracts.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/coverage_render.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/coverage_reuse.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/coverage_source.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/coverage_workspace.rs,
  tests/crates/vlie-xtask-tests/tests/it/coverage_commands/native.rs,
  tests/crates/vlie-xtask-tests/tests/it/coverage_commands.rs]

CI MUST report the line, region and function coverage of the unit tests
and of the gold fixtures as two reports that are never added up. The
merge queue, each commit on `main`, the nightly run and the release
preparation have both, and a pull request has the unit tests of the
crates it changes with the changed lines that none of them reaches. A
lower figure MUST NOT fail a build or hold up a merge. A failed
measurement MUST give a warning, and an incomplete report MUST list the
jobs without figures and withhold the comparison. Neither MUST change
the required test verdict. A package that ran tests of counted product
code MUST have a covered product file in its part. A test-only package
with no counted product dependency may have no coverage figures. CI
coverage MUST merge the readable raw profiles, warn with the name of
every rejected profile, and report the damaged profile count once per
measured job without withholding its figures or comparison. If no raw
profile can be read, the measurement MUST fail.

The unit tests are meant to reach the whole product by themselves, and
only a figure that no fixture adds to shows how far they are, while a
missing figure must not look like a good one.

## REQ-9444

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

After an edit to any diagnostics fixture, the diagnostics Vlie reports
from the database it analyzed before the edit MUST equal the diagnostics
a fresh database reports for the edited text.

An editor keeps one database across every keystroke, so a memo a change
failed to invalidate shows the user a stale diagnostic, and a fixture
analyzed once can't catch it.

## REQ-9445

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A diagnostics fixture MUST be able to state its text after an edit, with
the gold showing the diagnostics before the edit and after it.

A generic edit reaches only the paths it happens to touch, and a change
such as renaming a method that callers in another file use needs a test
written for that path.

## REQ-9446

- class: functional
- status: approved
- revised: 2027-01-01
- verification: behavioural
- tests: [tests/crates/vlie-xtask-tests/tests/it/coverage_commands.rs,
  tests/crates/vlie-xtask-tests/tests/it/coverage_plan_api.rs,
  tests/crates/vlie-xtask-tests/tests/xtask_contracts/gate.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/coverage_workspace.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/fixture_programs.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/jobs_plan.rs,
  tests/crates/vlie-testsuite/tests/it/main.rs,
  tests/crates/vlie-xtask-tests/tests/it/test_jobs_workflow.rs]

CI MUST run the workspace `nextest` suite and the diagnostics gold suite
to completion on GitHub-hosted runners in separate jobs, with each job
reporting its own independent verdict. Each test job MUST build its own
selected test packages with the coverage counters and run its assigned
tests once for both the verdict and the coverage figures. The build may
reuse compiler outputs, but every selected test MUST execute against the
build of the run's commit, independently of any cache hit. Shared test
executable archives and cache-only builds MUST NOT be used in CI.

`nextest`'s default filter excludes the gold test binary and stops at
its first failure, so running the gold suite sequentially after
`nextest` in the same job leaves every gold fixture unexecuted whenever
any workspace test fails.

## REQ-9460

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/counts.rs]

Every development job, code generation, corpus work, benchmarks, the
oracle and verdict capture, MUST start through `cargo xtask <job>`.

One entry point is what a contributor looks for first, and the `mise`
tasks and documentation already call jobs that way.

## REQ-9461

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/counts.rs]

The `vlie-xtask` crates (`vlie-xtask`, `vlie-xtask-core`,
`vlie-xtask-verify`, `vlie-xtask-release`, `vlie-xtask-editor-checks`,
`vlie-xtask-guide`, `vlie-xtask-test-stores`) MUST link no compiler or
analysis crate.

A dispatcher that links the parser can't run the code generator that
repairs the parser, and every engine edit rebuilds it.

## REQ-9462

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/codegen.rs]

The workspace test suite MUST fail when a committed generated source
file differs from what its generator produces from the current grammar.

## REQ-9463

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/tools/vlie-bench/src/bench/edit.rs]

Each benchmark run MUST measure one build of the analyzer, with one
build profile, and record that profile beside its figures.

`bench edit` today times opening a file with the dist binary and editing
it with the release analyzer linked into xtask, so one run mixes two
builds.

## REQ-9892

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-xtask-tests/tests/it/fuzz_workflow.rs]

A fuzz target MUST run the whole analysis pipeline, past the parser, on
inputs made by mutating real corpus files.

The existing targets stop at the parsers and the class reader, while
panics and deep recursion live in name resolution and inference.

## REQ-9464

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/crate_testing_docs.rs]

Each crate's root module MUST document the invariants its unit tests
guard in a `# Testing` table, and each row MUST name an existing test
function or gold tree.

An inventory that no check reads goes stale on the first test rename,
and a crate whose unit tests have no recorded purpose invites tests
outside the `REQ-9420` categories.

## REQ-9465

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [.github/workflows/policies.yml]

The required CI MUST fail when a file in `.github/workflows/` does not
parse as a workflow.

Some workflows run only at night or for a release, so a pull request
that breaks one would otherwise stay green.

## REQ-9989

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [SPC-0790]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A fixture file whose marker names it `sourcepath/...` MUST lie on the
fixture's source path, the directory `sourcepath`, and on no list of
files compiled: the verdict command passes that directory to javac as
`-sourcepath` and leaves the file out of the files javac compiles, and
the gold harness holds it as a source path file of the fixture's
compilation, so a fixture can carry javac's verdict on a file javac
reads on demand.

## REQ-9990

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [SPC-0790]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule_with_output_negative.java,
  tests/diagnostics/java/33-compilation/OutputDirRequiredWithModule.java]

A diagnostic fixture MUST compile with its `modulepath/<jar>/` JARs on
the module path named by its compiler options and with the `javac`
module options specified in its `//! options:` header line, in both the
gold harness and the verdict command, building each fixture JAR after
the fixture JARs its `module-info.java` requires and with those required
JARs on its own module path. `//! class-output: none` MUST omit the
automatic output location for both the verdict and the `-m` diagnostic
checks in the gold harness.

Rules that depend on JPMS module readability from the unnamed
module—such as `javac`'s `package.not.visible` when a module is not
named by `--add-modules`—cannot be faithfully tested without per-fixture
module-path compilation and dependency-ordered JAR builds.

## REQ-3435

- class: functional
- status: approved
- revised: 2026-12-25
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/coverage.rs]

The condition list of each implemented diagnostic code MUST have a row
of each kind that `TESTING_GUIDELINES.md` names as owed for its kind of
diagnostic, or a row that records why that kind can't apply.

REQ-9433 tests every condition a list names, but a list its author chose
freely leaves out the cases nobody thought of, such as an unresolved
type or a declaration read from a class file.

## REQ-3436

- class: functional
- status: approved
- revised: 2026-12-25
- verification: static

Each `quickfix` code action that isn't valid at every report of its
diagnostic MUST have a fixture in which the diagnostic is reported and
the fix isn't offered.

The fixture that applies a fix shows only the case the fix was written
for, and a wrong edit costs a user more than a missing one.
