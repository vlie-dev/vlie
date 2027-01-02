---
artifact: requirements
topic: semantic-analysis
revised: 2026-12-31
---

# Semantic Analysis requirements

## REQ-0400

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/database.rs]

Every Salsa query MUST record every input it reads as a dependency, so
that a changed input invalidates each result derived from it.

## REQ-0401

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A Salsa tracked struct or query return value MUST NOT hold a `rowan`
node, a `rowan` token or a typed-AST wrapper.

## REQ-0402

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_missing_operand.java,
  tests/layers/cst/kotlin/it_missing_operand.kt,
  tests/layers/cst/kotlin/it_missing_parameter_1.kt,
  tests/layers/cst/kotlin/it_newline_recovery.kt]

Parser error recovery MUST keep useful diagnostics and produce stable
green-tree output.

## REQ-1075

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The analysis driver MUST return unit reports in the caller's order under
every `Schedule`.

## REQ-1076

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_push.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs]

`vlie check`, the LSP server, the MCP server and the workspace daemon
MUST share the multi-file diagnostic driver in `vlie-analysis`. MCP and
daemon checks MUST use the shared check or session path for scheduling
and cancellation.

## REQ-1077

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs]

The analysis driver MUST let its caller choose the order in which units
are computed, so a batch run can minimize makespan and an editor can
finish the open file first.

## REQ-1078

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The analysis driver MUST produce identical reports for every `Jobs`
setting, serial or parallel.

## REQ-1200

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-name-resolution-tests/tests/it/java_constant_on_demand.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/java_constant_evaluation.rs]

A semantic phase MUST NOT panic or abort analysis on any input,
including partially broken code.

## REQ-1202

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A semantic failure in one construct MUST NOT stop analysis of sibling
expressions, other arguments, other members, or other functions.

## REQ-1203

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When overload resolution finds no applicable candidate, the analyzer
MUST keep the closest candidate so its types still feed hover,
completion, inlay hints, and agent context.

## REQ-1204

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a name refers to a symbol that the use site may not access or use
in that way, the analyzer MUST resolve the name to the intended symbol
and report the misuse, not report the symbol as missing.

## REQ-1205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

On an erroneous sub-expression, flow analysis MUST assume the most
permissive fact: a variable may be both assigned and unassigned, an
unknown callee may throw anything, and an unresolved switch selector is
exhaustive.

## REQ-1206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Supertype, `permits`, `requires`, and constructor-delegation walks MUST
detect revisits and cap depth, reporting a cycle once and breaking it.

## REQ-1207

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Name resolution and type inference MUST stay independently cached
queries, reusable by hover, completion, and go-to-definition.

## REQ-1208

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A purely structural rule MUST be emitted by the syntax analysis, even
when a compiler reports the same condition from a later phase.

## REQ-1209

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_syntax_error_after_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_syntax_error_in_type_position.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_declaration_after_argument_list.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_syntax_error_in_other_body.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_syntax-recovery.kt]

A syntax error in a Java or Kotlin file MUST NOT make `all_diagnostics`
drop another stage's diagnostics for the file. A body that holds a
recovery node withholds only the diagnostics `REQ-2723` names, and every
other body in the file MUST report what it reports when the file parses.

## REQ-1220

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A reserved diagnostic card MUST NOT be emitted until its emitter reports
no false positives on valid code.

## REQ-1221

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Where a reserved card has a sound structural or receiver-less use-site
subset, that subset SHOULD ship while the rest stays reserved under the
gap that blocks it.

## REQ-1222

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The analyzer MUST NOT emit `K06NNN MissingStdlibClass`, which stays
permanently reserved because a valid configuration always provides the
Kotlin stdlib.

## REQ-2900

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/hir_context_api.rs,
  tests/crates/vlie-analysis-tests/tests/it/java_hir_registry.rs]

An analysis MUST NOT mutate a model it reads.

## REQ-2901

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Every model builder query MUST be named after the model it produces,
with a variant written as a qualifier on that noun, never after the act
of building.

## REQ-2902

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Every analysis pass driver MUST traverse its IR without native call
recursion, so recursion depth never tracks nesting depth.

## REQ-2903

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: static
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/refinements/deep_bodies.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs]

The internal traversal of the `inference`, `file_import_map` and `cfg`
model builders MUST use an explicit worklist rather than native call
recursion.

## REQ-2904

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Each analysis pass MUST be one Salsa query that runs its whole check
registry in one traversal, with no check as a separate query.

## REQ-2905

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic that a model builder computes anyway to build its model
MUST be emitted by that builder as a model by-product, not by an
analysis.

## REQ-2906

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

User and Starlark analyses MUST run as HIR analysis checks over the
finished model, never inside a model builder.

## REQ-2907

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A code name for an analysis framework concept MUST match the name the
analysis framework page gives it; where the two differ, the code is
renamed.

## REQ-2908

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Code and documentation MUST NOT use "validator" or "analytics pass" as a
concept name; both concepts are an analysis.

## REQ-2909

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The HIR walk MUST visit a node's children in source order, completing
each child's enter and exit before the next sibling's enter.

## REQ-2910

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The HIR walk MUST fire a node's `exit` callback only after every child
of that node has been visited.

## REQ-2911

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Every diagnostic reference card MUST record the diagnostic's analysis
tier on its `Emission:` line.

## REQ-2912

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-testsuite/tests/it/semantic_tier_reads_no_inference.rs]

A semantic analysis check MUST NOT read an expression's inferred type.

## REQ-2913

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/crate_layering.rs]

A syntax analysis check MUST read only the CST.

## REQ-7370

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/check_jobs.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs]

`vlie check` MUST produce byte-identical output for every `jobs` value
on the same input.

## REQ-7372

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_resuming_contracts.rs]

The analysis driver MUST support cancellation of an in-flight batch from
its first version.

## REQ-7373

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

Parallel analysis MUST NOT raise the peak memory of `vlie check` without
the increase being measured and reported.

## REQ-7390

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

A change that makes `VlieDatabase` lose `Send` or `Clone` MUST fail to
compile in `vlie-salsa`.

## REQ-7391

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A parallel analysis API MUST NOT require its database type to be `Sync`.

## REQ-7392

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs]

When any unit in a batch is cancelled, the analysis driver MUST abandon
the whole batch and return a cancellation error to its caller.

## REQ-7396

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Parallel analysis MUST NOT run on rayon's global thread pool.

## REQ-7397

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

A file that analyzes without stack overflow on the serial path MUST NOT
overflow the stack when analyzed on a pool worker thread.

## REQ-7400

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

When memory rather than CPU count binds, `vlie check` SHOULD derive a
job count that keeps its peak memory within the configured memory limit
instead of being killed out of memory.

## REQ-7401

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/diagnostics/java/10-type-inference/MutuallyRecursiveVarInitializers.java,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_targeted-generic-overload-probe.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_generic-self-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion-indirect-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_indirect-recursion.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_mutual-recursion-cross-file-mutually-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_mutual-recursion-mutually-recursive-implicit-returns-are-flagged.kt,
  tests/diagnostics/java/10-type-inference/CrossFileMutuallyRecursiveVarInitializers.java,
  tests/diagnostics/java/10-type-inference/IndirectRecursiveVarInitializers.java,
  tests/diagnostics/java/10-type-inference/CrossFileIndirectRecursiveVarInitializers.java]

Before parallel analysis becomes the default, a gold fixture set of
mutually recursive Java and Kotlin bodies (direct and indirect, within
one file and across files) MUST produce byte-identical diagnostics at
`jobs` 1 and at `jobs` N.

## REQ-7402

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/check_jobs.rs]

CI MUST run at least one corpus project at `--jobs 1`, `--jobs 2`, and
`--jobs N` and fail when any two of the three outputs differ.

## REQ-7404

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

When a type's `extends` or `implements` clause is edited,
`parameterized_supertypes` for that type MUST return the edited
supertypes on the next query., high)

## REQ-7420

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/analysis/vlie-analysis-compilation/src/class_files.rs,
  tests/crates/vlie-analysis-tests/tests/it/compiled_class_diagnostics.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When the effective configuration disables every diagnostic kind an
analysis produces, that analysis MUST NOT run.

## REQ-7421

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/generated.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

Generated source files under a build output directory, such as
`target/generated-sources/`, MUST be indexed for completion, navigation,
and resolution.

## REQ-7422

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/diagnostics/java/50-unused-code/GeneratedSourceKeepsErrorsDropsLints.java,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/UnusedVariable_generated_source.kt,
  tests/crates/vlie-tests/tests/it/smoke.rs]

The analyzer MUST report compilation errors in generated source files
regardless of configuration.

## REQ-7423

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs,
  crates/base/vlie-core/src/path.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs]

Configurable diagnostics (lints and warnings) on generated source files
MUST be controlled by a setting that is off by default.

## REQ-7424

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-hir-tests/tests/it/scope_index_algorithm.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  tests/crates/vlie-name-resolution-tests/tests/scope_lookup.rs]

The total cost of name lookups inside one function body MUST NOT grow
quadratically with the size of that body.

## REQ-7426

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

A distributed Vlie binary MUST NOT be built with `target-cpu=native`.

## REQ-7427

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests:
  [tests/crates/vlie-xtask-release-tests/tests/release_contracts/passes.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_pgo.rs]

Profile-guided optimization and BOLT SHOULD run in the release pipeline
and not in developer builds.

Both are off for now. A release from a tag has neither, and a manual run
of the release workflow can turn on each of them. #3896 turns them on
again.

## REQ-8354

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When semantic analysis is not yet available, completion MUST still offer
syntax-only candidates, and offer semantic candidates once analysis is
available.

## REQ-8355

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/completion_types.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When a completion item for a type that is not imported is committed,
completion MUST insert the import.

## REQ-8356

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-ide-tests/tests/scale.rs]

A `workspace/symbol` query SHOULD answer in under 10 ms on a 50,000-file
project.

## REQ-8357

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/ide/vlie-ide-symbol-search/src/workspace_symbols.rs,
  tests/crates/vlie-ide-text-search-tests/tests/search.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_callables.rs]

When a file changes, the symbol index MUST update only the entries of
the changed file.

## REQ-8359

- class: functional
- status: approved
- revised: 2027-01-02
- verification: judgement
- verifier: person
- tests: [tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/splice.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_types.rs,
  tests/crates/vlie-ide-tests/tests/it/extract_local.rs,
  tests/crates/vlie-ide-tests/tests/it/splice.rs,
  tests/crates/vlie-parser-tests/tests/it/java_make.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_make.rs]

A refactoring MUST produce its edit as CST nodes built from HIR analysis
and spliced into the tree, with the formatter normalizing the result.

## REQ-8361

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A `DefId` MUST keep a stable identity across incremental edits.

## REQ-8362

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Java and Kotlin lowering MUST produce one shared HIR body model, with no
per-language HIR.

## REQ-8364

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The file import map MUST resolve star imports.

## REQ-8366

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs]

HIR lowering MUST record the lexical scopes introduced by lambdas, `for`
loops, `catch` clauses, try resources, `when` branches, and blocks.

## REQ-8368

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-family-nullability.kt,
  tests/crates/vlie-declaration-tests/tests/it/source_nullability_candidates.rs,
  tests/crates/vlie-declaration-tests/tests/it/source_nullability.rs]

The type system MUST normalize `org.jetbrains.annotations`, JSR-305,
Lombok, and Spring nullability annotations to the same nullability
values.

## REQ-8370

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Name resolution MUST apply public, protected, package-private, internal,
and private visibility at every step of the resolution order.

## REQ-8371

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Name resolution MUST resolve Java references to Kotlin declarations and
Kotlin references to Java declarations.

## REQ-8373

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_callable_refs.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverBinaryPropertyReference.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverNearMiss.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_callable_reference_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindings.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindingsBinaryExtensions.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_missing_in_receiver_tower.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_callable-reference-reflection.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_infer-scope-functions.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_postponed-atom-receiver-missing-member.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_scope-function-receiver-and-it-chain.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_postponed-atom-covariant-and-receiver-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_callable-reference-postponed-atoms-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-unresolved-member.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_callable-ref-arity-mismatch.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_callable-ref-recovery.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_mutable_lambda_receiver_property.kt,
  tests/layers/types/kotlin/CallableReferencePostponed.kt,
  tests/layers/types/kotlin/PostponedCallAtoms.kt,
  tests/layers/types/kotlin/PostponedAtomReview.kt]

Kotlin name resolution MUST resolve `this` and unqualified member access
through a priority tower of nested dispatch and extension receivers,
including those introduced by `with`, `apply`, `run`, `also`, and `let`.

## REQ-8376

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_branch-common-supertype-commutative.kt,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs]

When two types share no nearer common supertype, the least-upper-bound
computation MUST return `java.lang.Object` for Java code and
`kotlin.Any` for Kotlin code, which is `Any?` when either type can be
null.

## REQ-8380

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_binary_bound_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_recursive_enum_bound_negative.java]

Overload resolution MUST try strict applicability, then loose
applicability with boxing, then variable-arity applicability, and break
ties by choosing the most specific candidate.

## REQ-8381

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Type inference MUST resolve a method reference against its SAM target
type.

## REQ-8382

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Type inference MUST infer lambda parameter types from the SAM or
functional-type target, and from partial constraint-based local analysis
when no target type exists.

## REQ-8383

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/copies.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/flow_state/joins.rs,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt]

Smart-cast narrowing MUST survive branching and merge correctly at join
points without changing the variable's declared type.

## REQ-8384

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Type inference MUST apply the implicit boxing and widening coercions
wherever the language specification requires them.

## REQ-8385

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

Semantic tokens for a 1,000-line file SHOULD be computed in under 20 ms.

## REQ-8387

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_semantic.rs]

The semantic token provider MUST answer
`textDocument/semanticTokens/full/delta` with a delta against the token
result last retained for the document, or with a full result if the
requested result is unknown or evicted. Retaining results MUST be
bounded by the number of documents and total size.

## REQ-8388

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs]

The durability assigned to a Salsa input MUST NOT increase across
revisions.

## REQ-8389

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs]

Salsa invalidation MUST propagate through interned wrapper types so no
query returns a stale result.

## REQ-8392

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

The corpus checker MUST report zero unexpected `Expr::Missing` across
the full Java and Kotlin corpus.

## REQ-8393

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a name is unresolved, name resolution MUST report a typed
diagnostic at the span of the name.

## REQ-8394

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When one member of a receiver fails to resolve, as `bar` in `foo.bar`,
name resolution MUST still attempt the other members of the same
receiver, such as `foo.baz`.

## REQ-8395

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When import resolution fails, local names in the file MUST still
resolve.

## REQ-8398

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

An analysis layer MUST NOT panic on user code, including any Java or
Kotlin corpus file or stress test.

## REQ-8399

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An operation, cast, or call whose operand or argument has the error type
MUST yield the error type.

## REQ-8400

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a nullable value such as `String?` is assigned to a non-null type,
the analyzer MUST report the violation once and treat the value as the
non-null type for the rest of the analysis.

## REQ-8403

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When no overload is applicable, type inference MUST fall back to a
candidate, continue inference with that candidate's return type, and
report a precise arity, applicability, type-mismatch, or varargs
diagnostic.

## REQ-8407

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

Each analysis layer SHOULD report recovery quality metrics such as
cascade ratio, completeness, and error classification.

## REQ-8408

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/check_cli.rs,
  tests/crates/vlied-tests/tests/it/strict_structure_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-parser-tests/tests/it/structural_validation.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs]

A `--strict` mode of `vlie check` MUST fail on structural errors, such
as HIR arena inconsistencies, so CI catches them.

## REQ-8409

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When parsing fails for a region, the diagnostics pipeline MUST NOT run
type checking on it.

## REQ-8410

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a name is unresolved, the diagnostic SHOULD suggest the closest
existing name by fuzzy match.

## REQ-8411

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/code_action_imports.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When an unresolved name exists in the project or a library but is not
imported, the analyzer SHOULD suggest the import.

## REQ-8450

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/diagnostics/kotlin/16-delegation/AbstractDelegatedProperty_abstract_property.kt]

K02015 KAbstractPropertyWithInitializer MUST NOT fire on any file of the
Kotlin compiler's `codegen/box` test data, which contains no intentional
compiler errors.

## REQ-8452

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When every lambda boundary a non-local Kotlin `break` or `continue`
crosses is inline-transparent, including nested anonymous-function
arguments, flow analysis MUST NOT report it.

## REQ-8453

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

An invalid non-local `break` and an invalid non-local `continue` MUST
report distinct diagnostic codes.

## REQ-8454

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the completion prefix grows by typing in an unedited scope,
completion SHOULD filter its last full candidate list rather than query
visible names again, discarding the cached list on any edit to the file.

## REQ-8458

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_check_after_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_smart_cast_flow.kt]

A narrowing established before a loop MUST survive the loop when the
loop body never assigns the narrowed variable, and a post-loop null
check narrows regardless of unrelated assignments in the loop.

## REQ-8463

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/source_nullability_candidates.rs,
  tests/crates/vlie-declaration-tests/tests/it/source_nullability.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs,
  tests/pipeline/java/01-expressions/expr_annotated_cast.java,
  tests/pipeline/java/02-statements/stmt_qualified_annotated_local.java,
  tests/crates/vlie-inference-tests/tests/it/declared_bounds.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk_entry.rs,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_annotated-array-element-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_j-specify-array-element-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-family-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-nullable-bounds.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-record-accessor-nullability.kt,
  tests/layers/items/java/collector_headers/RecordMembers.java,
  tests/layers/items/java/collector_headers/AnnotatedTypes.java,
  tests/layers/items/java/AnnotatedRecord.java]

A Java type with a recognized not-null annotation MUST resolve to
not-null, and one with a recognized nullable annotation MUST resolve to
nullable. Recognition MUST use the resolved fully qualified annotation
name (REQ-2004). An unresolved or unrelated annotation MUST leave a Java
reference type's nullability unknown in the absence of a recognized
nullability annotation. A Kotlin type without `?` resolves to not-null.

## REQ-8465

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

When a source class `Dog` extends `Animal`, the subtype checker MUST
report `Dog` as a subtype of `Animal`.

## REQ-8466

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/pcla/components.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/exchange.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/merge.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/receivers.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/trial_properties.rs,
  tests/crates/vlie-inference-context-tests/tests/it/pcla/trials.rs,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nullable-postponed-receiver-sam-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaTypedWildcardAndExtensionProperty.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCrossBodyDelegation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaConstructorArgumentsRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaImplicitFunctionReceiverConstrainBuilder.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaDelegateConventionConstraints.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaRelatedBuilderVariablesRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterConstraintsRejectWrongMember.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaValueParameterReceiverFixation.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaReceiverFixationThroughBody.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaReceiverFixationThroughBodyReject.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderReceiverFixesTypeVariable.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderInferenceOfCallReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/BuilderCallsBoundTypeVariable.kt,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/types/kotlin/PclaConstructorArguments.kt,
  tests/layers/types/kotlin/PclaRelatedBuilderVariables.kt,
  tests/layers/types/kotlin/PclaValueParameterConstraints.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaCommittedCallsReject.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNullableOpenArgumentsAreClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaNullableOpenArgumentsReject.kt,
  tests/layers/types/kotlin/PclaCommittedBodyTypes.kt]

Kotlin builder inference MUST infer the type parameters of a builder
such as `buildList { add("x") }` or `buildMap { put(k, v) }` from the
calls in the lambda body. Relations between multiple type parameters
MUST constrain their types jointly.

## REQ-8467

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/pcla/storage.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/types/kotlin/PclaExpectedBuilderBody.kt]

Kotlin builder inference MUST solve a builder's type parameter from the
expected type, as in `val xs: List<String> = buildWith { }`, even when
the lambda body has no constraining calls, and fall back to the error
type when neither context nor body constrains it.

## REQ-8468

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The Java class literal `Foo.class` and the Kotlin expression
`Foo::class.java` MUST have type `Class<Foo>`.

## REQ-8470

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A Kotlin index assignment `base[i] = v` MUST dispatch to the receiver's
`set` operator and type-check `v` against its value parameter type.

## REQ-8473

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/java/10-type-inference/CapturedIntersectionPlatformNullabilityIsClean.java]

The assignability check MUST accept a `List<String>` where a
`List<? extends CharSequence>` is expected.

## REQ-8476

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a constant `int` expression is assigned to a `byte`, `short`, or
`char` variable, the analyzer MUST accept it if the value fits the
variable's type and report a type mismatch if it does not, per JLS
section 5.2.

## REQ-8478

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

When a raw type is assigned to a parameterized type, the analyzer MUST
still warn.

## REQ-8480

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

In `if (x instanceof String s)`, the binding `s` MUST have type `String`
and be in scope only in the then-branch.

## REQ-8481

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/inlay_hints.rs,
  tests/crates/vlie-ide-tests/tests/it/kotlin_declaration_hints.rs,
  tests/crates/vlie-ide-tests/tests/it/kotlin_property_types.rs]

For a Java `var` or Kotlin `val` or `var` declaration without a written
type, the server MUST return an inlay hint with the inferred type, such
as `: String` for `var x = "hello"`. For a Kotlin expression-bodied
function without a written return type, the server MUST return an inlay
hint with the inferred return type after the parameter list.

## REQ-8482

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/inlay_hints.rs]

For a lambda parameter without a written type, the server MUST return an
inlay hint with the inferred parameter type.

## REQ-8485

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/inlay_hints.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

For a Kotlin lambda literal whose function type has a receiver, the
server MUST return an inlay hint after its `{` with the receiver's type,
such as `this: StringBuilder` in `buildString { }`.

A scope function or a builder changes what `this` names with nothing in
the source saying so.

## REQ-8493

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/inlay_hints.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

For a Kotlin lambda literal written over several lines that has a label
and gives a value, the server MUST return an inlay hint with that label,
such as `^let`, before its last expression, and none for a one-line
lambda.

The last expression of a lambda is its value with no `return` to say so,
and in a long or nested lambda the reader can't tell which lambda takes
it.

## REQ-8483

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Inlay hint display MUST be togglable through the standard LSP
capability.

## REQ-8484

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_missing_in_receiver_tower.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_infer-scope-functions.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_scope-function-receiver-and-it-chain.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_postponed-atom-covariant-and-receiver-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-are.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_postponed-call-atoms-unresolved-member.kt,
  tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_mutable_lambda_receiver_property.kt,
  tests/layers/types/kotlin/PostponedCallAtoms.kt,
  tests/layers/types/kotlin/PostponedAtomReview.kt]

Inside the lambda of `obj.let { }` or `obj.also { }`, `it` MUST have the
type of `obj`, and inside `list.map { }` the element type of `list`, at
every level of nested scope-function chains.

## REQ-8486

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

A `suspend` lambda MUST remain assignable to a `suspend` functional type
parameter after type-parameter substitution, which preserves the
`suspend` flag on function types.

## REQ-8487

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

The assignability check MUST NOT silently accept a non-`suspend` lambda
where a `suspend` functional type is required.

## REQ-8488

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

For a Java record such as `record Point(int x, int y)`, constructor
lookup MUST find a canonical constructor whose parameters are the record
components, so `new Point(1, 2)` resolves without a type mismatch.

## REQ-8489

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

For each component of a Java record, method lookup MUST find an accessor
with the component's name, no parameters, and the component's type, so
`point.x()` resolves to `int`.

## REQ-8490

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/view_library_signature_docs.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_sources.rs]

When hovering a JDK or library symbol whose sources JAR (or the JDK
`src.zip`) is available, hover MUST show the Javadoc or KDoc extracted
from that source.

## REQ-8491

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-index/src/decl_queries.rs,
  crates/infer/vlie-inference-dataframe-kotlin/src/schema_properties.rs,
  tests/crates/vlie-declaration-tests/tests/it/java_extension_host_contract.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/dataframe.rs,
  tests/crates/vlie-inference-tests/tests/it/dataframe_refinement.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs,
  tests/diagnostics/java/06-resolution,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_lombok_host_cross_file_negative.java,
  tests/diagnostics/kotlin/06-resolution/DataFrameSchemaPluginInactive.kt]

Members generated by compiler plugins and annotation processors,
starting with Lombok, MUST be visible to name resolution, type
inference, completion, and navigation.

## REQ-8492

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/frontend/vlie-declaration-index/src/decl_queries.rs,
  tests/crates/vlie-workspace-extensions-tests/tests/it/extensions.rs]

A compiler-plugin extension MUST NOT mutate the CST. It augments the
HIR, item tree, or inferred declaration model with synthetic members
marked by origin.

## REQ-8495

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposure.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposureInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverInferredAnonymousReturn.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverNearMiss.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverPrivateExtension.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymous.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymousInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeNestedSealed.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeNestedSealedInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionLateinitGetterIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindings.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindingsBinaryExtensions.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindingsInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_without_a_target.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-empty-parameter-list-takes-no-parameter.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversPhases.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_without_a_target_is_the_outer_one.kt]

The Kotlin analyzer MUST report unresolved references at callees, bare
names, dotted qualifier segments, and member accesses, without flagging
constructor properties, `it`, context parameters, top-level properties,
enum entries, companion members, or matching extensions.

## REQ-8496

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/callable_references.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

The Kotlin analyzer MUST report wrong-kind references: an enum entry
used as a type, a classifier used as a value, a nested class reached
through an instance, a class used as a value without a companion object,
a package name in expression position, and a callable reference to an
annotation constructor.

## REQ-8498

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/diagnostics/kotlin/06-resolution/WrongReceiverCandidateResult.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverloadInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverload.kt,
  tests/diagnostics/kotlin/06-resolution/JasyncReceiverTransaction.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

The Kotlin analyzer MUST report overload resolution ambiguity and an
extension called on the wrong receiver type.

## REQ-8499

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/layers/types/kotlin/ContravariantDirectionTypes.kt,
  tests/layers/types/kotlin/NestedPartialCallTypes.kt,
  tests/crates/vlie-inference-call-completion-tests/src/branches.rs,
  tests/crates/vlie-inference-call-completion-tests/src/completion.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/completion/modes.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/reduction.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/only_input.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/resolution.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/upper_bounds.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/solver_forks.rs,
  tests/crates/vlie-inference-constraints-tests/tests/it/forks/budget.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_multifile_overload.rs,
  tests/diagnostics/kotlin/06-resolution/ScopeTowerAndImplicitReceiversProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/AnvilReceiverSequenceSeed.kt,
  tests/diagnostics/kotlin/10-type-inference/ArrowEitherRaiseReceiverAndKtorGetIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/ArrowEitherWrongErrorTypeFires.kt,
  tests/diagnostics/kotlin/10-type-inference/BuntingLocalClassDelegatedPropertyIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/CallableRefVarargSuspendCoroutineAndCompletionStageProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/DeferredLambdaNestedFactoryAndChainedGroupingProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/GradleActionSamWithReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/GradleActionWithoutSamWithReceiverFires.kt,
  tests/diagnostics/kotlin/10-type-inference/HeterogeneousLambdasListRetainsFunctionTypeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/HighArityUdfForwardingIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_contravariant-direction-resolves-from-upper-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_cyclic-sibling-bounds-fork.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_fork-point-intersection-call.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_fork-point-intersection-clean.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_inference-cause-incompatible-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_inference-cause-violates-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_nested-partial-call-satisfies-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinExpectedTypePropagationAndNestedComparatorIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/KotlinRawStarAndFunctionSamNearMissFires.kt,
  tests/diagnostics/kotlin/10-type-inference/MixedLambdaParamsObjectRefCompanionInvokeAndKFunctionIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_inference-cause-no-information.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_integer-literal-approximation-in-calls.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_integer-literal-approximation-mismatch.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_java-comparable-integer-literal.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-partial-call-beside-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-partial-call-expected-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_partial-completion-nested-call.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableLambdaResultNonNullBoundInfersNonNullIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/NullableTypeArgExtensionMatchesTypeParamReceiverIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/OverloadedSamAndFunctionLambdaInputsIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/PclaOverridesDefaultsAndRangeProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_declared-return-type-guides-generic-calls.kt,
  tests/diagnostics/kotlin/10-type-inference/SafeApplyBoundedExtMockitoStubbingAndNullMatcherIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/SamWithReceiverOptionOfAnotherPluginFires.kt,
  tests/diagnostics/kotlin/10-type-inference/SolverBoundsCapturesAndCodecProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/StarProjectedJavaPropertyAndNestedValidatorProbeIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/WhenThisFlatMapProjectedExtPropExplicitEnumAndReifiedIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_nested-partial-call-match.kt,
  tests/diagnostics/kotlin/11-call-application/OverloadSpecificitySeedFlatMapAndUdfProbeIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/OverrideDefaultsStdlibExtremaAndLowPriorityOverloadIsClean.kt,
  tests/diagnostics/kotlin/11-call-application/PlusAssignNullListPlusDatasetConsumerAndMapDelegateIsClean.kt]

When the constraint solver cannot fix a type variable of a Kotlin
generic call, the analyzer MUST report an inference error whose code
distinguishes the cause (no constraining information, conflicting
constraints, or an inference-derived upper bound), without flagging
generic calls that do infer.

## REQ-8512

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_class_constructors.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

A bare, receiver-less Kotlin constructor call such as `Plain()` inside a
function body MUST resolve as a constructor call, same-file or
cross-file, rather than be reported as an unresolved reference.

## REQ-8517

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_explicit_null_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartcastImpossibleOnImplicitInvokeReceiver_anonymous_object_method_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_value_stored_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_unknown_stored_type.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_preserving_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write_completed_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_type_breaking_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_shadowed_in_member_body.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_same_named_member_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_read_in_earlier_closure_member_read_order.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_nested_anonymous_object_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_lambda_write_null_checked.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_closure_in_anonymous_object_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_method_write_edit.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_method_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_in_place_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableBesideLocalFunction.kt]

When a method of an anonymous object, or a lambda or local function
inside any of its member bodies, stores a value outside the narrowed
type in a local `var` of the enclosing function, smart-cast analysis
SHOULD treat the variable as unstable. A write directly in the object's
`init` block, property initializer or accessor runs before the object is
used and SHOULD leave the variable stable. The same stored-type rule
applies to local-class members; every capturing assignment whose stored
type is a subtype of the narrowed type preserves that narrowing.

## REQ-8518

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible_binary_val.kt,
  tests/diagnostics/kotlin/17-smart-casts/CrossModulePropertySmartcastImpossible_inherited_this_qualified.kt]

Member-type resolution MUST resolve unqualified and `this`-qualified
reads of members inherited from a classpath (bytecode-origin) ancestor.

## REQ-8519

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs]

A top-level Kotlin function declared after a class with `val` or `var`
primary-constructor parameters MUST lower to a fully populated body and
receive every diagnostic it would receive if the class were removed or
reordered.

## REQ-8525

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_binary_imported_leaf_identity.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_binary_transitive_leaf.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_callable_names.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_sealed_when_imported_same_leaf.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_sealed_when_transitive_leaf.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_sealed_when_unrelated_leaf.kt,
  tests/layers/types/kotlin/SealedWhenTransitiveLeaf.kt]

When `ContextSensitiveResolutionUsingExpectedType` is enabled, a bare
identifier in a `when` branch that names a singleton `object` subtype
(direct or through sealed intermediates) of the subject's sealed type
SHOULD resolve against that sealed type, as a bare enum constant
resolves against the subject's enum type.

This contract includes transitive singleton subtypes even when the
reference kotlinc's expected-type qualifier does not expose them. The
diagnostic fixtures record the compiler verdict and verify the specified
subtype lookup behavior.

## REQ-8526

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/scope_tree_algorithm.rs]

When a diagnostic pass cannot resolve a construct soundly, as on parts
of the Kotlin standard library source, it MUST fail closed by emitting
no diagnostic rather than panic.

## REQ-8527

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs]

A name in a class-level property delegate lambda, such as a constructor
parameter inside `by lazy { x + 1 }`, MUST resolve against the scopes of
the body that lowered the lambda.

## REQ-8528

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_destructuring-lambda-components-are-typed.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_destructuring-lambda-components-mismatch.kt,
  tests/pipeline/kotlin/03-declarations/decl_bracket_destructuring_forms.kt]

Every name bound by a Kotlin `[x, y] ->` bracket destructuring lambda
MUST resolve to its component type, never to a platform-type fallback or
the error type.

## REQ-8530

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: evaluation
- tests: [tests/crates/vlie-testsuite/tests/body_scaling.rs,
  tests/crates/vlie-parser-tests/tests/it/type_param_owners.rs,
  tests/crates/vlie-cfg-tests/tests/it/persistent_bitset.rs,
  tests/crates/vlie-cfg-tests/tests/it/bitset.rs,
  crates/syntax/vlie-parser-java/src/lookahead.rs,
  tests/crates/vlie-inference-call-completion-tests/src/suspension.rs,
  tests/crates/vlie-hir-tests/tests/it/scope_index_algorithm.rs]

Analysis cost SHOULD NOT grow super-linearly in method-body size, so a
large generated parser file does not dominate a project's analysis time.

## REQ-8538

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests:
  [tests/crates/vlie-analysis-tests/tests/incremental_property/render.rs,
  tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVariableSmartcastImpossible_anonymous_object_method_write_edit.kt,
  tests/crates/vlie-analysis-tests/tests/incremental_property/single_file.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/patched_classes.rs,
  tests/crates/vlie-inference-tests/tests/it/dataframe_refinement.rs,
  tests/crates/vlie-hir-tests/tests/it/flow_skeleton_internals.rs,
  tests/crates/vlie-hir-tests/tests/it/query_api/flow.rs,
  crates/analysis/vlie-cfg-queries/src/flow_body.rs,
  tests/crates/vlie-cfg-tests/tests/it/flow_body_queries.rs,
  tests/crates/vlie-analysis-tests/tests/it/module_descriptors.rs]

A change that adds or widens a memo MUST come with a test that mutates a
Salsa input, re-queries, and compares the result with a fresh database.

## REQ-8539

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests: [tests/crates/vlie-salsa-tests/tests/it/declaring.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

The analysis pool SHOULD NOT make any benchmark project slower than a
serial run.

Evaluate all five check probes in `SPC-0830` at the default worker count
and at `--jobs 1`. Compare analysis-phase wall time with the same build
profile, cache conditions, and instrumentation settings. Report the
minimum and run-to-run spread for each probe.

## REQ-8540

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/discovery.rs,
  crates/analysis/vlie-analysis/src/lib.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs]

Two `vlie check` runs on an unchanged tree at the same worker count MUST
report identical diagnostics.

## REQ-8541

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/module_path_resolution.rs,
  tests/crates/vlie-analysis-tests/tests/it/module_graph_readability.rs,
  tests/crates/vlie-testsuite/tests/it/workspace_lints.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs]

Analysis code MUST NOT iterate a `std::collections::HashMap` or
`HashSet` seeded with `RandomState` where the order reaches output; it
uses `FxHashMap` and `FxHashSet`.

## REQ-8544

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a lambda is an argument of a diamond class instance creation, each
of its parameters MUST receive the type inferred from the created class
instance.

Per JLS 15.9.3, diamond type-argument inference incorporates the lambda
argument; leaving a lambda parameter untyped breaks hover, completion,
and every member call on that parameter.

## REQ-8546

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/semantic_tokens_contract.rs]

A range semantic tokens request MUST return every line of a multi-line
token that overlaps the requested range, including tokens that start
before the range or end after it.

Editors commonly request semantic tokens for only the visible viewport,
so omitting tokens that cross a range boundary leaves multi-line
comments or literals unhighlighted.

## REQ-9888

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlied-tests/tests/it/logging_runtime.rs]

When the analysis of one unit panics, the driver MUST report an
internal-error diagnostic for the unit that panicked and keep every
other unit's results.

For Kotlin files and Kotlin scripts the driver reports K90001
KInternalError. For Java files it reports J90001 JInternalError.

## REQ-9889

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/deep_analysis_default_stack.rs,
  crates/analysis/vlie-analysis-modules/src/module_graph/exports_leaks/type_syntax.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs,
  crates/syntax/vlie-syntax/src/parser/tree_sink.rs,
  tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs,
  crates/base/vlie-runtime/src/depth.rs,
  tests/crates/vlie-runtime-tests/tests/it/depth.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered/chain.rs,
  tests/crates/vlie-type-tests/tests/type_kind_model.rs,
  crates/analysis/vlie-analysis-modules/src/module_graph/sites.rs,
  tests/crates/vlie-cfg-tests/tests/it/java_switch_coverage_bounds.rs,
  tests/crates/vlie-cfg-tests/tests/it/flow_jumps.rs,
  tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk.rs,
  tests/crates/vlie-cfg-tests/tests/it/flow_depth.rs,
  tests/crates/vlie-hir-tests/tests/it/literal_lowering_values.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/capture/recursion.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/literal/approximation.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/forks.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/nullable_variable.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/self_type.rs,
  tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/solver_forks.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/deep_bodies.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/later_writes.rs,
  tests/crates/vlie-inference-context-tests/tests/it/refinements/qualified_places.rs,
  tests/crates/vlie-hir-tests/tests/it/deep_nesting_default_stack.rs,
  tests/crates/vlie-inference-tests/tests/restored/context.rs,
  tests/diagnostics/java/33-compilation/InternalLimit_long_left_associative_chain_negative.java,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_cyclic-sibling-bounds-fork.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InternalLimit_long_left_associative_chain_negative.kt]

Analysis MUST NOT overflow the stack on any input, on a thread with the
default stack size of the platform's Rust runtime.

A stack overflow kills the process, so no error handler can contain it.

## REQ-9906

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_membership.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/watched_files.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_ownership.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/crates/vlie-tests/tests/it/multiplatform.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_kmp_visibility.rs,
  crates/frontend/vlie-binary-archives/src/kotlin_project_structure.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlie-tests/tests/it/kmp_metadata.rs]

A source file that belongs to more than one compilation, such as a
Kotlin multiplatform common source set compiled for several targets,
MUST be analyzed against the dependencies of each compilation it belongs
to.

One file compiled twice can be correct for one target and wrong for
another. A diagnostic or a definition taken from one compilation alone
is then wrong for the other. A common compilation's dependencies on a
Kotlin Multiplatform library are the source sets of the library that
every platform compilation compiling it sees, as the build resolves
them.

## REQ-9954

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-corpus-tests/tests/it/cli.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/logging.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/daemon/parity.rs]

Every thread that runs analysis, in `vlie check` and in the LSP server
alike, MUST be created with a stack size set in MiB by the process's
`VLIE_STACK_SIZE` environment variable, defaulting to 256 MiB when the
variable is unset.

`VLIE_STACK_SIZE` MUST be read once at process startup and MUST NOT be
overridden by any editor setting or LSP `initializationOptions` key,
because analysis threads are created before `initialize` arrives; editor
plugins configure it through the process environment when launching
`vlie lsp`. Any value that is not a whole number, is below 64 MiB, or
exceeds 4096 MiB MUST be ignored with a warning on stderr and fall back
to the 256 MiB default: a stack smaller than 64 MiB can overflow on
deeply nested files before the analyzer's recursion budget triggers,
while a stack larger than 4096 MiB can cause thread creation to fail at
startup on the host operating system.
