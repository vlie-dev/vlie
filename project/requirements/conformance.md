---
artifact: requirements
topic: conformance
revised: 2026-12-30
---

# Conformance requirements

## REQ-5351

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-gold-tests/tests/it/agreement.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/counts.rs]

In a Java file, Vlie MUST report every Error and warning that javac 27
reports when it runs with `--should-stop=ifError=FLOW` and that has a
Vlie code, whatever another stage reported first in the file, its body
or its compilation, subject to the per-file availability cap in
REQ-8742. The exceptions are the Errors another requirement withholds:
the reachability and completion Errors of a body with a recovery node
(REQ-2723), an Error that follows from an Error value (REQ-5352), a
stray character already reported as undecodable (REQ-4076), a
module-dependent check over an unknown module (REQ-1112), an unresolved
name under an incomplete class path (REQ-1113), a documentation
reference an unresolved import or supertype could hold (REQ-9650), and a
check that needs a type Vlie can't resolve: the methods a class inherits
(REQ-4759, REQ-6846), the subtypes a sealed type permits (REQ-5053), and
the exceptions a call throws (REQ-5105). A comparison with a recorded
verdict MUST name the requirement for each Error withheld this way.

javac's default stop hides errors that stay real once the first one is
fixed, and which ones it hides depends on the order of files and on the
first mistake, so `int f() { int x = undefinedName; }` gets both its
unresolved name and its missing return.

Every Java version from 8 on stays supported: a project is judged by the
rules of its own release, as javac 27 applies them for that release.

## REQ-5352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-gold-tests/tests/it/agreement.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/01-syntax/ExpectedExpr_operand_missing_in_each_check.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_erroneous_operand_negative.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_erroneous_argument_negative.java,
  tests/crates/vlie-testsuite/tests/counts.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

In a Java file, a later stage MUST NOT report an Error that exists only
because an earlier stage's finding left an Error value behind, such as
an unreported exception from a call Vlie couldn't resolve.

javac's attribution and flow analysis treat an erroneous type as
neutral, so such an Error is a second report of one root cause and sends
the reader to code that is fine.

## REQ-5353

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-fixtures-tests/tests/it/verdict.rs,
  tests/crates/vlie-testsuite/tests/it/counterparts.rs]

For a Java diagnostic whose code names a javac counterpart, the position
javac 27 reports that error at MUST lie inside the diagnostic's range,
at its start when the range is empty, or be the position the diagnostic
records as javac's.

A range on the same line but outside javac's position marks another
construct than the one javac reports, such as the caught type `Ex2`
where javac reports the `catch` clause.

## REQ-5354

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A Java diagnostic's range MUST cover the erroneous construct: a
declaration-level error the declaration's header from its first modifier
keyword or declaration keyword to the end of its name, leaving out its
annotations, which are constructs of their own, an annotation error the
whole annotation from its `@`, a clause error the clause from its
keyword, a member selection error the `.` and the selected name, and a
missing token an empty range at the position javac reports.

An editor highlights the range, so a range on one point or on the wrong
token sends the user to the wrong thing to change, as `Tag` without its
`@` does for an annotation that doesn't apply.

## REQ-6040

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/binary_class_model.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_import_on_demand.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_not_a_class_file.java,
  tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_truncated_constant_pool.java]

Vlie MUST report an Error at each Java reference to a classpath class
whose class file is malformed or has a major version that `javac` for
the compilation's compiling Java Development Kit (JDK) rejects. The
compiling JDK is the toolchain JDK configured by the build for the
compilation, or else the JDK Vlie detects; a JDK of feature version `N`
accepts class-file major versions up to `N + 44`, and `N + 45` only
without the preview minor version.

`javac` reports `cant.access` for unreadable or unsupported-version
class files, whereas silently treating the class as absent hides the
root cause of downstream resolution errors. Evaluating major versions
against the compilation's compiling JDK matches the target build's own
`javac` (for example, JDK 27 accepts major version 71 class files).

## REQ-6042

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/CannotAccessClassFile_truncated_constant_pool.java,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

Vlie MUST continue resolving every other valid class in a classpath
archive when one or more class files in that archive are malformed or
have an unsupported major version.

Isolating class-file read failures to the affected entry prevents a
single unreadable or newer-version class inside a JAR or archive from
breaking resolution of unrelated classes in the same archive.

## REQ-6043

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-fixtures-tests/tests/it/kotlin_testdata.rs,
  tests/crates/vlie-fixtures-tests/tests/it/kotlin_testdata_modules.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/testdata.rs]

`vlie-oracle oracle --kotlin-testdata` MUST parse Kotlin compiler
diagnostic tests — including multi-file `// FILE:`, multi-module
`// MODULE:`, mixed `.kt` and `.java` tests, and compiler directives
(`// LANGUAGE:`, `// LANGUAGE_VERSION:`, `// API_VERSION:`,
`// OPT_IN:`, `// JVM_TARGET:`, `// TARGET_BACKEND:`) — through the same
`vlie-fixtures` test-data parser used by
`vlie-source-conformance-corpus`.

Sharing one parser eliminates drift between the parser corpus and the
conformance oracle and lets the oracle exercise both pure-Kotlin and
Java-plus-Kotlin interoperability tests from `kotlinc`'s test suite.

## REQ-6044

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/testdata.rs]

`vlie-oracle oracle --kotlin-testdata` MUST support filtering between
pure-Kotlin compiler tests and mixed Kotlin-and-Java compiler tests.

Separating pure-Kotlin tests from mixed-language tests lets conformance
runs isolate Kotlin-only diagnostics from Java-Kotlin interoperability
diagnostics.

## REQ-6808

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/examples.rs]

When a javac example's options carry a hidden `-XD` option, the
conformance oracle MUST run the example, passing the option to javac and
to the generated project as a compiler argument and turning on the Vlie
codes whose lint category names it, and count its rows in the figures,
because a build of user code can pass the same option and javac then
reports those rows.

## REQ-6809

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [SPC-0815]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a file's compilation passes a hidden javac option — `-XDfind=mode`,
`-XDuseBeforeDeclarationWarning`, or `-XDwarnOnAccessToMembers` — the
analysis MUST report the diagnostics whose javac lint category
corresponds to that option on the file unless configuration turns the
code off, because javac 27 reads these options from its command line
through `Analyzer.AnalyzerMode.getAnalyzerModes`, `Attr.checkInit`, and
`Check.checkAccessFromSerializableElement`.

## REQ-6929

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/examples.rs]

When javac's run of an example fails with no diagnostic that names a
file, because an option error stopped it before it read one, the oracle
MUST count Vlie's diagnostics of the example's files as unjudged and not
as Vlie-only lines, because javac's `Arguments.validate` and
`BaseFileManager.handleOptions` end the compilation before any file is
parsed, so javac gives no verdict on the files. The verdict helper reads
javac's diagnostics from its command line where `JavacTool.getTask`
throws `IllegalArgumentException` for a rejected option value, which the
command line reports as `compiler.err.illegal.argument.for.option`.

## REQ-9700

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

Every conformance figure Vlie reports MUST name the property it
measures: whether a file is accepted, where an error sits, which code it
carries, or how a name or type resolves.

The four properties fail independently, so one number over all of them
hides which one moved.

## REQ-9701

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/runs.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/examples.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/javac.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs,
  tests/crates/vlie-oracle-tests/tests/it/out_flag.rs,
  tests/crates/vlie-oracle-tests/tests/it/verdicts.rs,
  tests/crates/vlie-oracle-tests/tests/it/kotlin_testdata.rs,
  tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs]

For each Java or Kotlin source file it is given, the conformance oracle
MUST report whether `javac` or `kotlinc` accepts the file and whether
`vlie check` reports an error in it, when both tools' runs on the file's
test bundle hold a valid verdict. A run that crashes, ends abnormally,
can't start, or exits with an error and no diagnostic on a source file
holds no verdict: the oracle MUST report it as a failed run naming its
bundle, tool, and reason, and MUST count nothing from the bundle in any
conformance figure. For each valid source file it MUST compare the
compiler's and Vlie's attributed semantic types by source range and
role, including the types retained in rejected files. It MUST report the
union count, equal count, differing count and both sides of each
difference, including a missing observation, and retain both sets of
source-attributed records in the report artifact. Timing is collected by
the nightly workflow.

## REQ-9702

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs,
  tests/crates/vlie-oracle-tests/tests/it/verdicts.rs]

The conformance oracle MUST list, in one report, each compiler error and
each Vlie error by file and line, paired where both report the same file
and line and marked as unpaired where only one does.

## REQ-9703

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

The conformance oracle MUST compare a compiler diagnostic with a Vlie
code only through a recorded mapping from compiler keys to Vlie codes,
reporting a key the mapping lacks as unmapped.

Vlie's codes are finer than the compilers' keys by decision, so a direct
comparison of the two is undefined for some codes.

## REQ-9704

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/oracle.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

Every conformance oracle report MUST name the `javac` and `kotlinc`
versions that produced it.

A compiler's verdict changes between versions, so a report without them
can't be compared with a later one.

## REQ-9705

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/runs.rs]

A conformance figure computed only from code that compiles MUST be
reported as a false-positive measure.

Code that compiles can show an error Vlie reports wrongly, and never an
error Vlie misses.

## REQ-9706

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests: [tests/crates/vlie-gold-tests/tests/it/agreement.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

A conformance figure MUST NOT count a gold fixture as agreeing with a
compiler unless a compiler verdict recorded for that fixture agrees.

A gold file holds Vlie's own output, so without a recorded verdict it
agrees with Vlie by construction.

## REQ-9707

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-fixtures-tests/tests/it/kotlin_testdata.rs,
  tests/crates/vlie-fixtures-tests/tests/it/kotlin_testdata_modules.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/testdata.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/runs.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/annotation.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/test_dependencies.rs,
  tests/crates/vlie-oracle-tests/tests/it/kotlin_testdata.rs]

The false-negative measure MUST draw its inputs from compiler test
sources marked as rejected, read from the local cache and never
committed to the repository.

Real-world projects compile, so they hold no error for Vlie to miss. The
owner ruled on 2026-11-03 that no third-party code, test code included,
enters the repository.

## REQ-9708

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs]

When a `check-corpus` run reports an error whose file, line and code its
project's baseline doesn't record, the run MUST fail.

A count band let a new false positive pass whenever another with the
same code went away. The owner set the false-positive tolerance to 0 on
2026-11-01.

## REQ-9711

- class: functional
- status: approved
- revised: 2026-11-02
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs]

Every `check-corpus` project MUST be fetched at a recorded upstream
commit.

A branch moves, so a baseline taken on one checkout can't be compared
with a run on the next.

## REQ-9712

- class: functional
- status: approved
- revised: 2026-12-29
- verification: evaluation

Before differential fuzzing becomes a standing way to find defects, a
pilot with a fixed budget MUST record the defects it found and the hours
it took.

A timed Java pilot against `javac` 25.0.5 established a Java yield
figure within a 16-hour budget, while Kotlin differential fuzzing has no
measured yield figure yet; ranking differential fuzzing against other
defect sources requires measured pilot data before standing adoption.

## REQ-9714

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_toolchains.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_string_compound_assignment_reference_left_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_supplier_navigation_of_a_raw_result.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_supplier_navigation_to_a_wildcard_target.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_conditional_of_different_lower_bounds.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_conditional_of_lower_bounded_wildcards_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_kotlin_suspend_nothing_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_kotlin_suspend_result_bound.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_object_member_reference_on_a_captured_element_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_unboxing_type_variable_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_unboxing_transitive_type_variable_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_intersection_bound_covariant_return_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lub_of_a_raw_operand_is_raw_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_lub_reads_object_bounded_wildcards_as_unbounded_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_capture_dependent_upper_bound_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_clause_arguments_of_a_parameterized_class_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_nested_call_inner_class_outer_type_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_unchecked_nested_argument_erases_return_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_same_wildcard_argument_inference_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_inner_class_comparator_chain_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_capture_dependent_bound_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_array_constructor_varargs_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_wildcard_receiver_method_reference_bound_negative.java,
  tests/diagnostics/java/08-type-compatibility/IncomparableTypes_class_of_a_generic_array_negative.java,
  tests/diagnostics/java/08-type-compatibility/JupyterErasedSupertype_JavaUse.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_inapplicable_generic_overload_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_varargs_method_reference_arity_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_diamond_subclass_constructor_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_intersection_bound_specificity_negative.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_nested_generic_applicability_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaParameterTypesMismatch_trailing_array_dimensions_negative.java,
  tests/diagnostics/java/08-type-compatibility/LambdaReturnsValueForVoid_kotlin_unit_callback_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AbstractMethodNotImplemented_substituted_superclass_implementation_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_reordered_interface_bounds_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_reordered_class_bounds_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_kotlin_class_file_nested_type.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_top_level_dollar_kotlin_fun_interface_negative.java,
  tests/diagnostics/java/15-annotations/InvalidFunctionalInterfaceAnnotation_multiple_methods_same_substituted_signature_negative.java,
  tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled_private_enclosing_method_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_below_java_9_negative.java,
  tests/diagnostics/java/06-resolution/TypedReceiverConformanceLongBounds.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_raw_receiver_shadowing_method_type_param.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_method_ref_explicit_type_args_shadowing_negative.java,
  tests/diagnostics/java/11-call-application/TypeMismatch_reference_search_reads_a_type_variable_input_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_reference_through_an_unread_local_class_bound_negative.java,
  tests/diagnostics/java/11-call-application/InaccessibleMember_hidden_constructor_applicability.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_all_default_primary_constructor.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_default_constructor_boundaries.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_default_constructor_eligibility.java,
  tests/diagnostics/java/11-call-application/MuJingSamReceiver_Java.java,
  tests/diagnostics/java/33-compilation/InternalLimit_long_left_associative_chain_negative.java,
  tests/diagnostics/kotlin/06-resolution/JavaCovariantCloneKeepsItsReturnType.kt,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_collector_method_reference.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_generic_method_reference.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_stream_map_lambda.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_supplier_lambda.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_flat_map.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_collector_bound.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_dependent_bound.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_wrapped_lambda.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_mutually_f_bounded_capture_chain_negative.java,
  tests/diagnostics/java/10-type-inference/DiamondInferenceFailure_mutually_f_bounded_capture_negative.java,
  tests/diagnostics/java/10-type-inference/CaptureResultProjection_structured_target.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_unboxes_and_widens_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_unboxes_and_widens_shapes_negative.java,
  tests/crates/vlie-inference-tests/tests/it/java_callback_captures.rs,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_kotlin_subtype_overload_specificity_negative.java,
  tests/crates/vlie-inference-tests/tests/it/java_kotlin_overload.rs,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_covariant_clone_recursive_wildcard_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_covariant_clone_recursive_wildcard_missing_member.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_recursive_capture_projection_shapes_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_captured_wildcard_arguments_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_lambda_wildcard_result_negative.java]

Vlie MUST report no error-level diagnostic on a Java source file that
javac 27 compiles without an error at the project's language level.

The false-positive tolerance is zero: an error on code the compiler
accepts is a defect in Vlie, whatever the file.

## REQ-9715

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural

When javac 27 reports an in-scope error on a line of a Java source file
at the project's language level, Vlie MUST report an error-level
diagnostic on that line.

An error key is in scope when its condition can be decided from the
source files and the project model, including the classpath, modules,
language level, and source encoding; this includes release-gated
constructs, source-checkable limits (array dimensions, parameter counts,
string-constant length, and annotation array size), and encoding errors.
Error keys concerning javac command-line options, javac input/output
path handling, annotation processor execution, bytecode-generation
limits (code size, locals, stack, and constant pool), and
compiler-internal diagnostics are out of scope.

Every Java version from 8 on stays supported: a project is judged by the
rules of its own release, as javac 27 applies them for that release.

## REQ-9716

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-testsuite/tests/it/ktor_dsl_receivers.rs,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_parenthesized_types.kt,
  tests/diagnostics/kotlin/46-nullness/JavaGenericMemberPlatformReads.kt,
  tests/diagnostics/kotlin/06-resolution/MapNotNullInferredElementIsNonNull.kt,
  tests/diagnostics/kotlin/06-resolution/MiskReceiverScopes.kt,
  tests/diagnostics/kotlin/06-resolution/NestedExtensionReceiverMembersAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverload.kt,
  tests/diagnostics/kotlin/06-resolution/NiaReceiverPlatformOverloadInvalid.kt,
  tests/crates/vlie-ide-tests/tests/it/mapped_member_completion.rs,
  tests/crates/vlie-binary-library-tests/tests/it/fragment_name_budget.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_builtins_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs,
  crates/frontend/vlie-binary-archives/src/kotlin_project_structure.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-testsuite/tests/it/compilation_views.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-inference-tests/tests/it/companion_value_properties.rs,
  tests/crates/vlie-inference-tests/tests/it/dataframe_refinement.rs,
  tests/diagnostics/kotlin/06-resolution/ExplicitImportOutranksDefaultNamedImport.kt,
  tests/diagnostics/kotlin/06-resolution/ExplicitJavaObjectMonitorReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/ExplicitJavaObjectMonitorReceiverInvalid.kt,
  tests/crates/vlie-name-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered/chain.rs,
  tests/diagnostics/kotlin/06-resolution/TimerTaskReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindings.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindingsBinaryExtensions.kt,
  tests/diagnostics/kotlin/06-resolution/TypedContextParameterBindingsInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceBinaryDollarClass.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceBinaryRecord.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceBinaryReflection.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceCrossFileExtensions.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceEnumImports.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceGenericResults.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInheritedSetter.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidArray.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidRecord.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidSetter.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceJavaMappedMembers.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceJavaRecord.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceNestedScopes.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceNullableCalls.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceReifiedClassReference.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceTupleMapping.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_class_file_property_jvm_getter_does_not_hide_extension.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_explicit_import_extension_falls_back_to_default_import.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_on_platform_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_dispatch_tower.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_does_not_answer_nullable_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_losing_inferred_type.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_most_specific_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_on_platform_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_implicit_dispatch_extension_property_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_call_chain.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_receivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_receiver_type_argument.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_class_file_property_jvm_getter.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_class_file_property_jvm_getter_siblings.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_enum_implicit_superclass_with_interfaces.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_enum_lambda_receiver_does_not_expose_entries.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_explicit_java_generic_overload_keeps_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_functions_take_no_part_in_name_reads.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_interface_static_path_of.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_static_field_does_not_hide_inherited_instance_field.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_static_field_does_not_shadow_synthetic_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_static_field_instance_access_siblings.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_class_constructors.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_function_does_not_hide_variable.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_mapped_members_in_nested_java_subclass.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_mapped_members_through_kotlin_exception_class.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_mapped_properties_in_java_subclass_bodies.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_member_function_does_not_hide_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_member_function_does_not_hide_property_type.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_direct.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_finally.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_overridden_function_property_shadows_super.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_read_of_unfit_extension_function.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_type_parameter_beside_function_of_its_name_is_no_value.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_in_default_import_lambda.kt,
  tests/diagnostics/kotlin/06-resolution/WgtunnelReceiverPlatforms.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_abstract-base-concrete-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_any-over-abstract-interfaces.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_concrete-over-binary-interface.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_diamond-reabstracted-other-concrete.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_property-ignores-function.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_single-concrete-over-abstract.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/AmbiguousSuper_subsumed-concrete-remaining-type.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_constructor-parameter-scope.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_local-statement-order.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_nested-local-bindings.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/InaccessibleOuterClassReceiver_property-beside-functions.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/KspReceiverSuper.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/ReviewReceiverAnvilCompanionFactory.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_binary-enum-entries.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_bound-singleton-reference-arity.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_common-property-type.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_implicitly-typed-lambda-to-java-non-sam-interface.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_java-raw-supertype-compatible.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_receiver-function-interchange.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_unsigned-companion-constants.kt,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_value-class-companion-property.kt,
  tests/diagnostics/kotlin/10-type-inference/AnvilReceiverSequenceSeed.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_function-type-overload-beats-a-vararg-of-a-fun-interface.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_java-sam-competing-object-overloads.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_kotlin-callback-competing-any.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_lambda-before-selection-takes-target-inputs.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_member-overloads-across-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_member-receiver-function-types-the-lambda-parameter.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_nothing-gives-the-parameter-a-type-non-class-receiver.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_nothing-gives-the-parameter-a-type.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_operator-callbacks-take-operator-targets.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_qualified-generic-constructor-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_star-projected-for-each-untyped-lambda.kt,
  tests/diagnostics/kotlin/10-type-inference/CannotInferParameterType_star-projected-for-each.kt,
  tests/diagnostics/kotlin/10-type-inference/DependencyAnalysisReceiverComparators.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceBounds.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceInvalid.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceOverloadedInfix.kt,
  tests/diagnostics/kotlin/10-type-inference/ForkhandlesReceiverInferenceValidator.kt,
  tests/diagnostics/kotlin/10-type-inference/GuardedExtensionReceiverSatisfiesNonNullBound.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-binary-overload-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_java-generic-null-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback-java-generic-rigid-and-target-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_platform-generic-fallback.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_safe-call-forwarded-bound.kt,
  tests/diagnostics/kotlin/10-type-inference/InferredTypeViolatesBounds_vararg-providers-in-overloaded-call.kt,
  tests/diagnostics/kotlin/10-type-inference/JavaSamPlatformCallableRefIsClean.kt,
  tests/diagnostics/kotlin/10-type-inference/KandyOrdinaryReceiversScales.kt,
  tests/diagnostics/kotlin/10-type-inference/LeakCanaryReceiverConstructors.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-parameter-branches.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_invoked-value-parameter.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionExtensionOnClassName.kt,
  tests/diagnostics/kotlin/06-resolution/CompanionExtensionOnClassNameBinary.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitExtensionPropertyBesideMethodIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitItCalledOnAReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitItOnAReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitJavaPropertyBesideMethodIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitReadClassifierAndPackageClean.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitReadLocalFunctionsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitReadMappedAccessorsClean.kt,
  tests/diagnostics/kotlin/06-resolution/InheritedBinaryMembersInReceiverLambdas.kt,
  tests/diagnostics/kotlin/06-resolution/JasyncReceiverTransaction.kt,
  tests/diagnostics/kotlin/06-resolution/JavaStarImportDoesNotShadowKotlinList.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionPropertyOnPlatformSyntheticPropertyFeedsCallIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionSiblingsOnPlatformResultAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_values_whose_invoke_takes_no_lambda_hide_no_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_values_with_no_invoke_hide_no_receiver_function.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOnWrongPlatformReceiverFires.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_java-generic-constructor-expected-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-indexed-generic-call.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nullable-postponed-receiver-sam-bounds.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_pending-arguments-take-the-chosen-candidate.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_property-receiver-takes-no-expected-type.kt,
  tests/diagnostics/kotlin/10-type-inference/RdDelegatedCollectionConstructors.kt,
  tests/diagnostics/kotlin/10-type-inference/RdGeneratedSerializerRegistry.kt,
  tests/diagnostics/kotlin/10-type-inference/RdReceiverReactive.kt,
  tests/diagnostics/kotlin/11-call-application/AnvilReceiverBinaryCollection.kt,
  tests/diagnostics/kotlin/11-call-application/AnvilReceiverMappedCollection.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversIr.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversPhases.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversReflectiveInvocation.kt,
  tests/diagnostics/kotlin/11-call-application/CompilerExtensionReceiversRegistration.kt,
  tests/diagnostics/kotlin/11-call-application/DependencyAnalysisReceiverTruth.kt,
  tests/diagnostics/kotlin/11-call-application/ForkhandlesReceiverInferenceFold.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_bound-object-reference-predicate.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecBinaryOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteHandlerSpecOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteSamCallbackOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ContextSensitiveResolutionAmbiguity_enum_companion_extension_when.kt,
  tests/diagnostics/kotlin/06-resolution/ContravariantCallableReferenceConjunctionIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/DataFrameSchemaPluginInactive.kt,
  tests/diagnostics/kotlin/06-resolution/DefaultNamedImportsOutrankStarImports.kt,
  tests/diagnostics/kotlin/06-resolution/DependencyAnalysisReceiverCollections.kt,
  tests/diagnostics/kotlin/06-resolution/DependencyAnalysisReceiverGradle.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinaryProperties.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceBinarySamProperty.kt,
  tests/diagnostics/kotlin/06-resolution/DslReceiverConformanceInvokePriority.kt,
  tests/diagnostics/kotlin/06-resolution/EnumEntriesStayOffInstanceReceivers.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/BuiltinOverrideReturnsWithoutStdlibAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnInPlatformView.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnIsClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/OverrideReturnsWithUnresolvedHierarchyAreClean.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/RdReceiverMappedDefaults.kt,
  tests/diagnostics/kotlin/15-annotations/AnvilReceiverGenerated.kt,
  tests/diagnostics/kotlin/16-delegation/GenericGetValueOnOtherTypeArgumentIsMissing.kt,
  tests/diagnostics/kotlin/17-smart-casts/CapturedVarAssignedAndReadInSameLambda.kt,
  tests/diagnostics/kotlin/17-smart-casts/CompanionEqualityDisjunctionNarrowsLocal.kt,
  tests/diagnostics/kotlin/17-smart-casts/ContractSmartCastInExpectedTypeLambda.kt,
  tests/diagnostics/kotlin/17-smart-casts/DslReceiverConformanceSmartCast.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_alternative_type_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_classpath_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_extension_getter_contract_else.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_member_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/InapplicableCandidate_unrelated_types.kt,
  tests/diagnostics/kotlin/17-smart-casts/JasyncReceiverStartup.kt,
  tests/diagnostics/kotlin/17-smart-casts/JavaBytecodeUnannotatedParamAcceptsNullableVar.kt,
  tests/diagnostics/kotlin/17-smart-casts/JavaSourceUnannotatedParamAcceptsNullableVar.kt,
  tests/diagnostics/kotlin/17-smart-casts/KotlinBinaryDefaultAndVarargSmartcastDemand.kt,
  tests/diagnostics/kotlin/17-smart-casts/LambdaReturnOwnershipSmartcastDemand.kt,
  tests/diagnostics/kotlin/17-smart-casts/QualifiedStablePropertyCallApplicability.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionAndSafeCallValNarrowsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/StoredConditionValNearMiss.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnreachableCode_unreachable_after_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_generic_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_multiplatform_getter_contract.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_elvis_write.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_non_null_proofs.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_guard.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnresolvedReference_safe_cast_null_origins.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_common_non_null_join.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_do_while_reachable_exits.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_guarded_assignment_in_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_inline_loop_exit_after_assertion.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_loop_compound_condition.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_alternative.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_disjunction.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_safe_call_equality_non_literal.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_while_conjunction_reassignment.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnstableSmartcastNotDemandedByNullableOrPlatformTarget.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_step_with_parameter.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/TypeMismatch_increment_result_smart_cast.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_android_consumer.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_get_or_else.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_jvm_consumer.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_map_values.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_binary_inline_lambda_platform_views.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_expression_body.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_refining_platform_view.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_refining_platform_view_android.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NoReturnInFunctionWithBlockBody_exhaustive_when_return.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_explicit_type_gate_accepted.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_local_property.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_local_property_before_forbid.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_implicit_type.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInFunctionWithExpressionBody_local_property_initializer.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignOnSmartCastReceiver.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DslReceiverConformanceAssignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DslReceiverConformanceBinarySam.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariableSelectedCallee.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_exhaustive_when_assignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_exhaustive_when.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_sealed_below_java_17.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_java_sealed_not_covered.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lateinit_local.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_non_exhaustive_when.kt,
  tests/diagnostics/kotlin/11-call-application/MixingNamedAndPositionalArguments_named-after-default-and-trailing-lambda.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingLaterReceivers.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingLazyReceiver_Source.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingSamReceiver_Binary.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingSamReceiver_Source.kt,
  tests/diagnostics/kotlin/11-call-application/NamedArgumentsNotAllowed_java-bytecode-named-arg-falls-back-to-kotlin-extension.kt,
  tests/diagnostics/kotlin/11-call-application/NonVarargSpread_non-trailing-vararg-and-spread.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_property-not-invoked.kt,
  tests/diagnostics/kotlin/11-call-application/ReviewReceiverCallFailures.kt,
  tests/diagnostics/kotlin/11-call-application/SparkReceiverSamWrappers.kt,
  tests/diagnostics/kotlin/12-nullability/MiskReceiverSam.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-mapped-member-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_hidden-callable-source-extrema.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_iterable-extrema-nullability.kt,
  tests/crates/vlie-inference-tests/tests/it/refinements.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_settings.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_generation_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_tests.rs,
  tests/crates/vlie-project-tests/tests/it/kotlin_sync.rs,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_nullable-type-variable-occurrence-stays-nullable.kt,
  tests/diagnostics/kotlin/12-nullability/TypedReceiverConformanceInvalidComponents.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_enclosing-builtin-member-extension.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_infer-check-not-null-stdlib.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-sam-nullable-param-to-string.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nested-result-sequence-map-not-null.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-to-string-inside-class-and-extension.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-to-string-safe-let.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-member.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_common-inherited-call-in-platform-view.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-type-argument-callback-targeting.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_explicit-type-argument-selects-generic-overload.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generated-companion-serializer-local-meta.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generated-companion-serializer-review.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generated-companion-serializer-siblings.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_generated-companion-serializer.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_hidden-receiver-property-getter-sibling.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_hidden-receiver-property-getter.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-project-configurations-calls.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-bounds.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-fallback.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-refused.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-tower.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-tower.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-member-platform-arguments.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-generic-setter-flexible-listener.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-nullability-merge.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_java-override-specialized-nullability.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_local-receiver-function-values.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_member-receiver-function-property-errors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_member-receiver-function-property.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_outer-property-behind-nearer-method-and-local-function.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-binary-factory.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-binary-functions-are.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-shadowed-by-implicit-receiver.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_sum-of-callback-inputs.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_explicit-type-argument-recovery-and-mapping.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-sibling-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_implicit-project-configurations-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_implicit-receiver-getter-over-static-field.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_implicit-receiver-method-does-not-shadow-extension-property.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_inherited-default-override.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_local-and-invoke-mapping.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_package-qualified-binary-alias-constructor.kt,
  tests/diagnostics/kotlin/11-call-application/JasyncReceiverArrays.kt,
  tests/diagnostics/kotlin/11-call-application/JavaBytecodePlatformGenericParameterAcceptsNullable.kt,
  tests/diagnostics/kotlin/11-call-application/JavaPlatformGenericParameterAcceptsNullable.kt,
  tests/diagnostics/kotlin/11-call-application/JavaSyntheticPropertyNullCheckCallApplicability.kt,
  tests/diagnostics/kotlin/11-call-application/JupyterErasedSupertype_Use.kt,
  tests/diagnostics/kotlin/11-call-application/JupyterReceiverConformanceJson.kt,
  tests/diagnostics/kotlin/11-call-application/KspReceiverGradle.kt,
  tests/diagnostics/kotlin/11-call-application/MiskReceiverJavaCalls.kt,
  tests/crates/vlie-tests/tests/it/multiplatform.rs,
  tests/crates/vlie-tests/tests/it/multiplatform/inline_callables.rs,
  tests/layers/types/kotlin/SingletonQualifiedCallableReferences.kt,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constructors.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_imports.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_multifile_overload.rs,
  tests/diagnostics/kotlin/01-syntax/GetAfterLocalProperty.kt,
  tests/diagnostics/kotlin/01-syntax/GetAfterLocalPropertyNestedClass.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/HiddenCallableBinaryImports.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ImportOfCommonAnnotationAcrossPlatformViewsIsClean.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/ImportOfMissingCommonAnnotationIsFlagged.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/AndroidTestFriendMembersAreVisible.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_java_field_access_siblings.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_java_field_does_not_hide_kotlin_property.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_java_field_hides_inherited_java_field.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_java_field_multi_bound_receiver.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_java_field_on_inner_receiver_does_not_shadow_outer_property.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_private_member_on_inner_receiver_siblings.kt,
  tests/diagnostics/kotlin/06-resolution/AbstractMemberNotImplemented_mapped_java_interface.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposure.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverAnonymousExposureInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverBinaryPropertyReference.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverCompanionNullable.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverGenericBeanAssertion.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverGenericBeanAssertionInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverInferredAnonymousReturn.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverNearMiss.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverNullableBranch.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverPrivateExtension.kt,
  tests/diagnostics/kotlin/06-resolution/AdditionalTypedReceiverSerialization.kt,
  tests/diagnostics/kotlin/06-resolution/AnnotatedNullableCallbackDefaults.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverBinaryDsl.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverFactory.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverInfix.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverLegacyDefaultForwarders.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverMiscControls.kt,
  tests/diagnostics/kotlin/06-resolution/AnvilReceiverReflection.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryEnumEntries.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryEnumEntriesAtStable.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryEnumEntriesStaticAndInstance.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryEnumInstanceExtensions.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryEnumInstanceScope.kt,
  tests/diagnostics/kotlin/06-resolution/BinaryMultifileOptionConvertDelegatesAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/BoundedFunctionTypeParameterOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/CallableReferencesInStringParsingAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymous.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeAnonymousInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeNestedSealed.kt,
  tests/diagnostics/kotlin/06-resolution/ClassifierScopeNestedSealedInvalid.kt,
  tests/diagnostics/kotlin/06-resolution/JavaSyntheticPropertyBesideMethod.kt,
  tests/diagnostics/kotlin/06-resolution/JavaSyntheticPropertyBesideOverride.kt,
  tests/diagnostics/kotlin/06-resolution/JupyterReceiverConformanceDependency.kt,
  tests/diagnostics/kotlin/06-resolution/JupyterReceiverConformanceFlow.kt,
  tests/diagnostics/kotlin/06-resolution/JupyterReceiverConformanceReflection.kt,
  tests/diagnostics/kotlin/06-resolution/KandyOrdinaryReceiversSelectors.kt,
  tests/diagnostics/kotlin/06-resolution/KandyOrdinaryReceiversStatsMappings.kt,
  tests/diagnostics/kotlin/06-resolution/KspReceiverLexical.kt,
  tests/diagnostics/kotlin/06-resolution/KtorEmbeddedServerReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorParametersBuilderReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorRouteHandlerReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorTestApplicationReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverCallbacks.kt,
  tests/diagnostics/kotlin/06-resolution/LeakCanaryReceiverNested.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionPropertyOnPlatformResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_class_name_companion_callbacks_and_java_getters.kt,
  tests/diagnostics/kotlin/06-resolution/NoCompanionObject_companion_invoke_constructor_lambda_targets.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_bare_member_call_beats_extension_and_java_getter.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_priority.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_equally_specific_extensions.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_explicit_generic_callback_tower.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_explicit_java_generic_callback.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_function_over_sam.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_generic_override.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_sam_priority_review.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_vararg_and_fixed_generic_overload_arities.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewReceiverJupyterGradle.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewReceiverLeakCanaryScreenHost.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewReceiverWgtunnelTypes.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverBinaryContext.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverNearMiss.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverNiaFlatMap.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverSparkFeatures.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverSparkProduct.kt,
  tests/diagnostics/kotlin/06-resolution/ReviewTypedReceiverSparkStreaming.kt,
  tests/diagnostics/kotlin/06-resolution/SparkOverloadedBinaryReceivers.kt,
  tests/diagnostics/kotlin/06-resolution/SparkTypedCallbacks.kt,
  tests/crates/vlie-testsuite/tests/it/nullable_java_generic_call_chain.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_kmp_visibility.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/diagnostics/java/06-resolution/UnresolvedField_kotlin_enum_entries.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_inferred_jvm_field_types.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_inferred_property_members.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_actual_constructor_inherits_defaults.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_actual_constructor_without_refinement.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_all_default_primary_constructor.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_default_constructor_boundaries.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_kotlin_default_constructor_eligibility.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritsIncompatibleReturns_kotlin_inferred_getter.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_kotlin_inferred_accessors.java,
  tests/diagnostics/kotlin/06-resolution/ExplicitReceiverIgnoresEnclosingBuiltin.kt,
  tests/diagnostics/kotlin/06-resolution/ExplicitReceiverIgnoresEnclosingJavaMember.kt,
  tests/diagnostics/kotlin/06-resolution/ExplicitReceiverIgnoresEnclosingJavaOverload.kt,
  tests/diagnostics/kotlin/06-resolution/ExplicitReceiverIgnoresEnclosingValues.kt,
  tests/diagnostics/kotlin/06-resolution/ExpressionExpectedPackageFound_function_names_hide_no_package.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOnNestedPlatformResultIsClean.kt,
  tests/crates/vlie-inference-tests/tests/it/java_kotlin_overload.rs]

Vlie MUST report no error-level diagnostic on a Kotlin source file that
kotlinc compiles without an error at the project's language version and
features.

## REQ-9717

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_rejected_constructor_lambda_targets.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenExpectSubject.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenFunctionValue.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenSampledShapes.kt,
  tests/diagnostics/kotlin/22-exhaustiveness/NoElseInWhenUnstableSubject.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasParameterOverloads.kt,
  tests/diagnostics/kotlin/06-resolution/AmbiguousContextArgument_call_tower_review_context.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-extension-property-dispatch.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_guarded_assignment_in_loop.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_null_result.kt,
  tests/diagnostics/kotlin/17-smart-casts/UnsafeCall_nullable_join.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lambda_not_run_in_place_suspend.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_lateinit_local_val.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitReadPropertyBesideMethodFires.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_package_qualified_overload_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_vararg_overload_genuine_ambiguity.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_nullable-type-variable-occurrence-stays-nullable.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_nullable-type-parameter-unsafe-member.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_unsafe-call-on-nullable-map-element.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_call-tower-review-diagnostics.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-sibling-near-miss.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_hidden-receiver-property-getter-near-miss.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_nested-partial-call-unconstrained.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_enum_implicit_superclass_near_miss.kt]

When kotlinc reports an in-scope error on a line of a Kotlin source file
at the project's language version and enabled features, Vlie MUST report
an error-level diagnostic on that line.

A kotlinc diagnostic is in scope when it applies to standard JVM Kotlin
source analysis, including kotlinc JVM interop checks. Diagnostics
belonging to experimental or preview language features behind opt-in
flags (JVM value objects, explicit backing fields, rich errors, version
overloads, companion blocks and extensions, equality bounds, and
name-based destructuring), opt-in compiler checkers (unused-return-value
checker and explicit-API mode), non-JVM targets (such as the JS
`dynamic` type), missing-stdlib classpath checks, compiled binary
metadata or ABI version checks, bytecode code-generation settings
(`-jvm-default` and bytecode target), script compilation,
compiler-plugin interaction, and compiler-internal fallback errors are
out of scope.

## REQ-9720

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural

When javac 27 reports an in-scope warning on a line of a Java source
file, Vlie MUST be able to report a warning-level diagnostic on that
line, enabled by default exactly when javac 27 reports that warning with
no `-Xlint` option.

A javac 27 warning key is in scope when its condition can be decided
from the source files, class files on the classpath, and the project
model; warnings concerning javac command-line options, javac
input/output path handling, annotation processor execution, and
compiler-internal keys are out of scope. Under default settings matching
javac 27 with no `-Xlint` option, uncategorized always-on warnings and
the categories `dep-ann`, `strictfp`, `requires-transitive-automatic`,
`opens`, `module`, `removal`, `preview`, `identity`, and `incubating`
are enabled by default, while all other `-Xlint` categories and hidden
`-XD` warnings default to off.

Every Java version from 8 on stays supported: a project is judged by the
rules of its own release, as javac 27 applies them for that release.

## REQ-9721

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/builtin_operators.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/extension_receivers.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/gates.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/lambda_values.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/nullable_receivers.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/read_only_receivers.rs,
  tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/type_mismatch.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs,
  tests/diagnostics/kotlin/12-nullability/MiskReceiverSam.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-annotations-of-one-type.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-declaration-annotations-first.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-ignored-annotation.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-scope-defaults.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-unread-annotation_before_compiler_2_3_20.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-unspecified-nested-nullness.kt,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-unspecified-nullness-is-not-inherited.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_explicit-nullable-type-arg-bytecode-warn.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_explicit-nullable-type-arg-callback-warn.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_explicit-nullable-type-arg-lv23-gate.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_explicit-nullable-type-arg-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_extension-explicit-origin-lv23-gate.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatchBasedOnExplicitTypeArgumentsForJava_extension-explicit-origin-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverMutabilityMismatchBasedOnJavaAnnotations_mutability-bytecode-warn.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverMutabilityMismatchBasedOnJavaAnnotations_mutability-ignore-gate.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverMutabilityMismatchBasedOnJavaAnnotations_mutability-lv25-default-strict.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverMutabilityMismatchBasedOnJavaAnnotations_mutability-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverNullabilityMismatchBasedOnJavaAnnotations_java-qualifiers-warn.kt,
  tests/diagnostics/kotlin/12-nullability/ReceiverNullabilityMismatchBasedOnJavaAnnotations_vertx-lv24-default-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_android-recently-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_bytecode-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_extension-receiver-elements.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_extension-receiver-suppression.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_ignored-family-turns-defaults-off-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_ignored-jspecify-turns-defaults-off-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jakarta-lv20-default-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_java-scope-defaults-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_java-scope-defaults_before_compiler_2_0_20.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jspecify-ignore-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jspecify-lv20-default-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jspecify-null-marked-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jspecify-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jsr305-argument-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jsr305-ignore-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_jsr305-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_mixed-origin-attribution-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_mutability-extension-operator-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_nested-lambda-return.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_nested-lambda-return_before_compiler_2_2.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_nowarn-configured-off.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_nullability-flag-package-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchBasedOnJavaAnnotations_unknown-type-silent.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchWhenFlexibilityChanges_sam-constructor-jdk-bytecode-warn.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchWhenFlexibilityChanges_sam-constructor-lv20-gate.kt,
  tests/diagnostics/kotlin/12-nullability/TypeMismatchWhenFlexibilityChanges_sam-constructor-strict-gate.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeCall_java-annotation-of-an-array.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_default_off.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnreachableCode_wextra.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/UnusedVariable_never_used.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/DivisionByZero.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/EmptyRange.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/EmptyRange_default_off.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/EmptyRange_wextra_alone.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_warning_enhancement.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/TrimMarginBlankPrefix.kt]

When the reference kotlinc reports an in-scope warning on a line of a
Kotlin source file, Vlie MUST be able to report a warning-level
diagnostic on that line, enabled by default exactly when kotlinc reports
that warning without an opt-in compiler flag, and enabled for a module
whose compiler arguments carry the flag that opts in (`-Wextra`, or
`-Xuse-fir-experimental-checkers` for a warning only kotlinc's
experimental checkers report).

The
[reference compilers](../specs/SPC-0790-gold-test-harness.md#reference-compilers)
are the newest stable releases, and the oldest supported language
version is Kotlin 2.0.

## REQ-9722

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/parse.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

The conformance oracle MUST compare, line by line, the warnings javac
reports with every lint category enabled and the warnings kotlinc
reports with the warnings Vlie reports.

## REQ-9723

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/annotation.rs,
  tests/crates/vlie-oracle-tests/tests/it/kotlin_testdata.rs]

The conformance oracle MUST analyze each Kotlin input in Vlie against
the same Kotlin standard library that kotlinc compiles it against, and
each Kotlin compiler test against the same annotation definitions as
kotlinc, recording a test whose annotation definitions are unavailable
as an invalid comparison.

Without it, an unresolved reference to a standard library name counts as
a Vlie false positive that is really a difference in setup.

## REQ-9724

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/base/vlie-diagnostics/src/diagnostics/keymap.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

The conformance oracle's mapping from compiler diagnostics to Vlie codes
MUST be able to map one compiler key to several Vlie codes,
distinguished by the reason fragment or the symbol kind the compiler
reports.

javac's `prob.found.req`, for example, covers four Vlie codes by its
fragment.

## REQ-9725

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Every Vlie Java error code mapped to a javac error key MUST fire on the
line of each in-scope javac diagnostic example for that key.

A mapped code that stays silent on javac's own diagnostic example hides
a false negative behind a diagnostic mapping that appears covered.
Examples that require out-of-scope compiler behavior—such as javac
command-line options, annotation processor execution,
bytecode-generation limits, or multi-root module-source-path flags not
representable in a plain source project—are excluded.

## REQ-9726

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/09-generics-and-type-arguments/TypeDoesNotTakeParameters.java]

A type declared in one project module MUST be visible from another
project module only when the second module depends on the first.

Without this, `class X {}` in a module with no dependency edge to a
module using its own member class `X<T>` produces a false `J09005`
there.

## REQ-9727

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A simple type name in Java MUST resolve to a member type of the
innermost enclosing class that declares or inherits one of that name
before any type of the same name in the package or in an import, as JLS
6.4.1 shadows them.

## REQ-9728

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java simple type name is used and two type-import-on-demand
declarations of a compilation unit each make a different type of that
name visible, Vlie MUST report the use as ambiguous, as JLS 7.5.2
requires.

`List` under `import java.util.*;` and `import java.awt.*;` is the case
javac rejects with `ref.ambiguous`.

## REQ-9729

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/java/20-reachability-and-returns/ConstantConditionReadsKotlinUnsigned.java]

Java reachability and definite assignment MUST treat a condition as
constant exactly when it is a constant expression under JLS 15.29,
including constant variables and folded operators, and never when it is
not one, such as `false && x`.

## REQ-9730

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-inference-flow-facts-tests/tests/it/loop_refinement_edges/blocks.rs,
  tests/layers/types/java/JavaSwitchYieldExits.java,
  tests/layers/types/java/JavaJumpExits.java,
  tests/layers/types/java/JavaEnhancedSwitchExits.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

An exhaustive Java switch, with or without a default label, MUST be
treated as completing normally only through its arms and jumps that
leave them, as JLS 14.11.3 and 14.22 specify.

A sealed-type switch whose every arm returns is otherwise reported as
missing a return.

## REQ-9731

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Java definite assignment MUST analyze every catch block and finally
block of a try statement from the state that holds before the try block,
as JLS 16.2.15 specifies, whether or not the try block contains an
operation that can throw.

## REQ-9732

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Java definite assignment MUST analyze the bodies of lambda expressions,
local and anonymous classes and switch guards against the state at the
point where each appears, as JLS 16.1.10 and 16.2 specify.

## REQ-9733

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

Vlie MUST judge a Java local variable effectively final by the rules of
JLS 4.12.4, which ask whether the variable is definitely unassigned
before each assignment.

## REQ-9734

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The type of a Java numeric operator expression MUST be the type JLS 5.6
numeric promotion and the operator's section of JLS 15 give it, so that
`a + b` with byte operands has type `int` and `b << 1` has the promoted
type of `b`.

## REQ-9735

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java unary, binary or compound assignment operator is applied to
operand types its section of JLS 15 doesn't allow, Vlie MUST report an
error at the operator.

## REQ-9736

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-context-tests/tests/it/utils/captures/java_wildcards.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Java expression typing MUST apply capture conversion, JLS 5.1.10, to
every expression whose type is parameterized with a wildcard, so that
`l.add(Integer.valueOf(1))` on `List<? extends Number> l` is rejected.

## REQ-9737

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/java/08-type-compatibility/ConditionalCommonSupertypeCommutative.java,
  tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs]

The least upper bound of Java reference types MUST be computed as JLS
4.10.4 defines it, an intersection type where several minimal supertypes
remain, so that an element of `List.of(1, "a")` is assignable to
`Serializable`.

## REQ-9738

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/ModifierNotAllowed_004.java,
  tests/diagnostics/java/02-modifiers-and-declaration/IllegalMethodBody_explicit_abstract.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_8.java,
  tests/diagnostics/java/02-modifiers-and-declaration/AbstractStrictfp_release_17.java]

Vlie MUST report every Java modifier and modifier combination that the
JLS forbids for the kind of declaration it appears on, including
classes, interfaces, enums, records, constructors, methods, fields and
local declarations.

## REQ-9739

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_library.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideVarargsMismatch_library.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideIncompatibleReturn_renamed.java,
  tests/diagnostics/java/13-overriding-and-inheritance/OverrideThrowsBroaderChecked_indirect.java,
  tests/diagnostics/java/13-overriding-and-inheritance/AnonymousDiamondMethodNotOverride_parameters.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_generic.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedNameClash_partial.java,
  tests/diagnostics/java/13-overriding-and-inheritance/InheritedMethodsNameClash_generic.java]

Vlie MUST apply the JLS 8.4.8 rules for overriding and hiding to every
Java method that a class inherits, whatever its return type and whether
static or instance, so that a private supertype method, which is never
inherited, is never treated as overridden.

An unresolved supertype in source or bytecode MUST leave resolved method
pairs checkable and prevent conclusions that require the complete
hierarchy. Changes to a declaration or its classpath MUST invalidate the
affected inherited signatures.

## REQ-9740

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtypeImplicitPermits_negative.java]

When a sealed Java class or interface has no permits clause, Vlie MUST
take its permitted direct subclasses to be those declared in the same
compilation unit, as JLS 8.1.6 and 9.1.4 specify.

## REQ-9741

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

The Java lexer MUST accept exactly the literals, escape sequences and
Unicode escapes JLS 3 accepts, so that `"\08"` and `'\uD800'` lex
without an error and `0o17` doesn't lex as one literal.

## REQ-9742

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When Java source uses a language feature that its project's release
doesn't have, Vlie MUST report the use as an error, and as a disabled
preview feature where the release has the feature only as a preview and
preview isn't enabled.

## REQ-9743

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

Vlie MUST NOT report a coercion of a value of unknown nullability to
non-null in Java source, because Java source has no non-null types to
coerce to.

## REQ-9744

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A Kotlin diagnostic that kotlinc reports as a warning until a language
feature is enabled and as an error after it MUST have the level kotlinc
gives it for the file's language version and features.

## REQ-9745

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/pair.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

The conformance oracle MUST report a Vlie diagnostic that has no
compiler counterpart apart from the compiler-parity figures, because the
compiler can't confirm or refute it.

## REQ-9746

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-oracle-tests/tests/it/verdicts.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When the conformance oracle compares inputs that the compiler sees
separately, Vlie MUST see each input without any declaration from
another input.

A run that let examples see each other reported 19 false positives that
disappear when each example runs alone.

## REQ-9747

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

The conformance oracle MUST count a line where the compiler reports only
a warning and Vlie reports an error as a false positive.

## REQ-9748

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a lambda body, a local or anonymous class or a switch guard uses a
local variable declared outside it that isn't final or effectively
final, Vlie MUST report an error, as JLS 6.3.2, 15.27.2 and 8.1.3
require.

## REQ-9749

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-declaration-tests/tests/it/warm_types.rs,
  tests/layers/items/java/CompactMembers.java,
  tests/layers/items/java/query_headers/Script.java,
  tests/diagnostics/java/27-version-gates/CompactSourceFile_member_types_negative.java,
  tests/diagnostics/java/27-version-gates/CompactSourceFile_member_type_before_main.java]

At Java 25 and later, Vlie MUST analyze a compilation unit whose top
level declares methods or fields outside any class as one implicitly
declared final top-level class holding those members, as JLS 7.3 and
8.1.8 specify.

## REQ-9750

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/27-version-gates/CompactSourceFile_negative.java,
  tests/diagnostics/java/27-version-gates/CompactSourceFile_member_types_negative.java]

Vlie MUST resolve names in a compact compilation unit as though it
declared `import module java.base;`, as JLS 7.3 specifies.

## REQ-9751

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/typed_java_ast.rs,
  tests/crates/vlie-declaration-tests/tests/it/module_import_invalidation.rs,
  crates/frontend/vlie-declaration-resolution/src/import_map.rs,
  tests/diagnostics/java/25-modules/ImportModule_project_and_jar_negative.java]

A single-module-import declaration MUST make visible, on demand, every
public top-level type of every package that the named module exports to
the importing module, including through modules it requires
transitively, as JLS 7.5.5 specifies.

## REQ-9752

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/24-initialization-and-construction/ReferenceBeforeConstructorCalled_member_uses_by_resolution.java,
  tests/diagnostics/java/24-initialization-and-construction/AssignInitializedFieldBeforeConstructor.java,
  tests/diagnostics/java/24-initialization-and-construction/ReturnBeforeConstructorInvocation.java]

When a statement in a Java constructor's prologue, before its explicit
constructor invocation, uses the instance under construction other than
by assigning one of its fields that has no initializer, or contains a
`return`, Vlie MUST report an error, as JLS 8.8.7 specifies.

## REQ-9753

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/InconvertibleCast_primitive_patterns.java,
  tests/diagnostics/java/08-type-compatibility/InconvertibleCast_primitive_patterns_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_primitive_preview.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_primitive_preview_negative.java,
  tests/diagnostics/java/22-exhaustiveness/PatternDominated_primitive_preview.java,
  tests/diagnostics/java/22-exhaustiveness/PatternDominated_primitive_preview_negative.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_primitive_switch_selector.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_primitive_instanceof_operand.java,
  tests/diagnostics/java/27-version-gates/PreviewFeatureDisabled_primitive_record_component.java,
  tests/diagnostics/java/27-version-gates/PrimitivePatternsUnsupported_switch_selector.java]

When preview features are enabled for a Java 25 project, Vlie MUST
accept and type patterns and `instanceof` tests of primitive types as
the Java 25 preview of primitive types in patterns specifies.

## REQ-9754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-hir-tests/tests/it/java_field_init_context.rs,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_second_top_level_class.java]

When a Java blank final instance field isn't definitely assigned at the
end of a constructor that doesn't invoke another constructor of its
class, Vlie MUST report an error, as JLS 8.3.1.2 and 16.9 require,
whether the class declares that constructor or gets a default one.

## REQ-9755

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-type-tests/tests/it/cross_language_mapping.rs,
  tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_rigid_array_arguments.java]

Vlie MUST treat a Java type as a subtype of a type variable that isn't
being inferred only when JLS 4.10.2 makes it one, so that `return "x";`
in `static <S> S make()` is rejected. A rigid type variable MUST retain
its rigidity at every depth of an invariant type argument, including
array elements.

## REQ-9756

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/RepeatedInterface_004.java]

When a Java class or interface names the same interface twice among its
direct superinterfaces, however each is spelled, Vlie MUST report an
error, as JLS 8.1.5 and 9.1.3 require, so that
`implements Runnable, java.lang.Runnable` is rejected.

## REQ-9757

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/13-overriding-and-inheritance/InheritsGenericWithDifferentArgs_004.java]

When a Java class or interface is a subtype of two different
parameterizations of one generic interface anywhere in its supertype
closure, Vlie MUST report an error, as JLS 8.1.5 requires.

## REQ-9758

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/14-class-kind-semantics/SealedTypeWithoutSubtypes.java,
  tests/diagnostics/java/14-class-kind-semantics/PermittedSubtypeNotClosed.java,
  tests/diagnostics/java/14-class-kind-semantics/LocalClassExtendsSealed.java]

Vlie MUST report every violation of the sealed-hierarchy rules of JLS
8.1.1.2, 8.1.6 and 9.1.4, including a sealed class with no permitted
subclass, a permitted subclass that is neither final, sealed nor
non-sealed, and a local class that extends a sealed class.

## REQ-9759

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/gradle_public/compiler_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/java_classpath_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs,
  crates/workspace/vlie-sync-maven/src/recovery.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/effective.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/effective_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/tree.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/version.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/nested_merge.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_merge.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/recovery.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/unpacked.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/wire.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/wire_pom.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/wire_graph.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_ownership.rs]

`vlie sync` MUST give each module the project's default build compiles
the same source roots and compile classpath that build uses for it,
including dependencies selected by a classifier or a test-jar type, the
dependencies a `pom`-type dependency declares, and the compile-scope
transitives of a `provided` dependency, each resolved at the version the
declaring module's own dependency management pins.

A dependency the build resolves and sync drops turns every use of it
into an unresolved-name Error on code that compiles: error-prone's
`org.safere` dependency and netty's classifier-selected QUIC artifact
show it.

## REQ-9760

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs]

`vlie check` MUST NOT report an Error-severity diagnostic on a file that
no module of the project's default build compiles, such as a module only
listed in an inactive profile or a test-input file under a resources
directory.

The build never compiles such a file, so its errors say nothing about
the project; the file stays in the workspace for navigation.

## REQ-9761

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/gradle_public/compiler_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/generation_integration_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/generation_integration_tests.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/recovery.rs]

`vlie sync` MUST run the source generation the default build runs before
it compiles a module, including annotation processors, for Maven and
Gradle alike, and add the generated-source roots to that module.

A project that compiles has run its generators, so analyzing it without
their output reports Errors the build never sees.

## REQ-9762

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/wrapper_tests.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/nested_merge.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_merge.rs,
  tests/crates/vlie-project-tests/tests/it/concurrency.rs]

When a directory of one build holds a complete build of another kind, or
a Gradle build includes another with `includeBuild`, `vlie sync` MUST
resolve that build with its own tool and merge its modules into the
project model.

An included Gradle build that fails standalone dependency verification
MUST retain verification during a retry through its enclosing build.
Malformed output left by an interrupted sync MUST NOT prevent the retry.
If the build still produces no model, sync MUST preserve the outer model
and report the failure.

A build included through a nested build by a `..` path MUST merge once,
with the same path and module id as when included directly, and no `..`
component in a module's id or paths. Only the outermost build's root
decides that a path leaves the project: such a module path or source
root MUST be dropped with a warning that names the module and path.

An included build can depend on plugins whose checksums appear only in
the enclosing build's verification metadata. Resolving the build on its
own can leave its sources without their compile classpath.

## REQ-9763

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compiler.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compilations.rs]

In a module that compiles Java and Kotlin together, a Java reference to
a Kotlin declaration in the module's sources or on its classpath MUST
resolve as javac resolves it against the Kotlin compiler's output.

Java conformance is the current target and Kotlin conformance is
postponed, but Java code in a mixed module calls Kotlin, so a project
model that drops either language's roots or classes breaks the Java
analysis too.

## REQ-9764

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/bounds.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs]

In a Java call, an inference variable with no proper lower bound and no
error-typed constraint MUST resolve to the greatest lower bound of its
proper upper bounds, `Object` included (JLS 18.4).

javac accepts such a call, and resolving the variable to the error type
instead reports an Error where that type meets a check that doesn't
absorb it.

## REQ-9765

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/capture_bound.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/resolution.rs,
  tests/crates/vlie-inference-constraints-java-tests/tests/it/policy/scheduling.rs,
  tests/crates/vlie-inference-constraints-tests/tests/it/bounds.rs,
  tests/crates/vlie-inference-constraints-tests/tests/it/constraints/resolution.rs,
  tests/crates/vlie-inference-constraints-tests/tests/it/session/captures.rs,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_dependent_return_capture_negative.java,
  tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_capture_reads_each_declared_bound_negative.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_return_capture_declared_bound_fixed_to_object.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

Java inference MUST represent and incorporate the capture bound and the
`throws` bound of JLS 18.1.3, as JLS 18.3.2 and 18.4 use them.

Without them a call whose argument has a wildcard type, or whose method
declares `throws E` for a type parameter `E`, can't be solved as javac
solves it.

## REQ-9766

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-inference-constraints-kotlin-tests/tests/it/policy/boundary.rs,
  tests/crates/vlie-inference-tests/tests/restored/walk_func.rs]

A Java-only inference rule MUST be reachable only through the Java
inference policy, never from a call in a Kotlin file.

Kotlin conformance is postponed, and mixed projects depend on Kotlin
calls keeping today's results while Java inference changes.

## REQ-9767

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/counts.rs]

On a Java file that javac 27 rejects, Vlie MUST NOT report an
Error-severity diagnostic on a line where javac reports no error when
invoked with `--should-stop=ifError=FLOW`.

An Error diagnostic on a line that javac does not flag is either a
cascading follow-on from an earlier root cause or a misplaced span, both
of which direct the user to valid code. Running javac with
`--should-stop=ifError=FLOW` ensures javac reports errors through flow
analysis rather than stopping at an earlier compiler phase and leaving
real errors unreported.

## REQ-9770

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

Vlie MUST type every classpath class, method and field from its
`Signature` attribute when it has one, including the type arguments of
each enclosing class of an inner class type, and from its descriptor
only when it has none.

javac types compiled members this way, so a field `List<String> names`
read as a raw `List`, or `Gen<T>.Inner<String>` read as `Gen<T>`, loses
Errors javac reports and reports Errors on code javac accepts.

## REQ-9771

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs]

Java name resolution MUST NOT reach a classpath member that is synthetic
or a bridge, or one whose access, read from the member's flags and, for
a member type, from its `InnerClasses` entry, javac 27 would refuse from
the referencing code.

A Java file that reads `this$0`, calls a private constructor, names a
private member type or reaches a Kotlin class's private backing field
compiles under Vlie today and fails under javac.

## REQ-9772

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-index/src/decl_provider.rs,
  tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_jdk.java,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_jdk_source_16_negative.java]

Every Java check that uses a fact of a source type MUST get the same
fact from a classpath type, read from its `Exceptions`,
`PermittedSubclasses`, `Record`, `ConstantValue` and `Deprecated`
attributes, its deprecation annotation and its abstract and default
methods.

An unreported `IOException`, a class implementing a sealed interface it
isn't permitted by, or a missing abstract method gets an Error when the
library is source and nothing when the same library is a jar.

## REQ-9773

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/versions.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_platform_selection.rs,
  tests/crates/vlied-tests/tests/it/toolchain_engine.rs]

For a module whose release is N, Vlie MUST read the JDK's classes and
each multi-release jar's entries as `javac --release N` selects them:
the JDK's API at release N, and a jar's highest versioned entry at or
below N.

Read from the running JDK 27, `List.of(1).reversed()` resolves in a
release-17 module that javac rejects, and a multi-release jar's base
entry hides a method its version 17 entry adds.

## REQ-9775

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/config.rs]

Project sync MUST record a module's `--release` level apart from its
`-source` level, taking the release only from a setting javac reads as
`--release`: Maven's `<release>` or `maven.compiler.release`, and
Gradle's `options.release`.

`javac --release 17` reads the JDK's classes as release 17 publishes
them, and `javac -source 17` on JDK 21 reads all of JDK 21, so a model
that records `<source>17</source>` as a release hides `List.reversed()`
from code javac compiles.

## REQ-9776

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java expression appears where JLS 5 gives it a target type, Vlie
MUST report an error if the expression's type isn't compatible with that
target in that context, wherever the context is: a field or local
initializer, a `return` value, an assignment's right-hand side, a
condition, an array index or dimension, a switch selector or result, or
a conditional operand.

The check ran only on local initializers, so `int f = "a";` as a field
and `return "b";` from an `int` method passed unreported.

## REQ-9777

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_004.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_004.java,
  tests/diagnostics/java/11-call-application/AmbiguousMethodInvocation_004.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_negative_002.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_record_and_object_receivers.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_record_and_object_receivers_negative.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_record_and_object_receivers.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_record_constructors.java,
  tests/diagnostics/java/11-call-application/VarargsArgumentMismatch_record_constructors.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_unresolved_receiver.java]

When no method or constructor is applicable to a Java invocation by JLS
15.12.2, or more than one is maximally specific, Vlie MUST report an
error, whatever the invocation's form: an unqualified or
receiver-qualified method call, a call with explicit type arguments, a
class instance creation, or a `this(...)` or `super(...)` call, and
whether the declaration comes from source or the classpath.

This includes record creations with implicit, compact or explicit
canonical constructors and calls to `Object` methods on arrays, type
variables, captures and intersections.

## REQ-9778

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When Java code in a static context, as JLS 8.1.3 defines one, refers to
`this`, `super`, an instance member or an inner class instance of an
enclosing class, by a simple name or a type-qualified one, Vlie MUST
report an error.

A static context includes a static method, a static initializer, a
static field initializer and a static nested class, so
`static { int x = n; }` with an instance field `n` is rejected.

## REQ-9779

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/module_path_resolution.rs,
  tests/crates/vlie-analysis-tests/tests/it/module_graph_readability.rs,
  crates/frontend/vlie-library-index/src/jdk_modules.rs,
  crates/frontend/vlie-binary-archives/src/module_descriptor/descriptor.rs,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead_004.java,
  tests/diagnostics/java/25-modules/ImportModuleDoesNotRead_negative_002.java,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/04-visibility-and-access/PackageNotVisible_module_path_chain_through_plain_requires.java,
  tests/diagnostics/java/04-visibility-and-access/TypeNotVisibleAcrossModule_module_path_owner_read_by_add_reads.java]

A JDK type MUST be visible from Java code in a named module only when
that module reads the JDK module declaring it, directly or through
`requires transitive`, and that module exports the type's package to it,
as JLS 7.7 specifies.

With no command-line overrides, a named module that requires only
`java.base` can't use `java.sql.Connection` or
`sun.nio.ch.DirectBuffer`. It doesn't read `java.sql`, and `java.base`
doesn't export `sun.nio.ch` to it.

## REQ-9780

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

Java expression typing MUST treat an expression as a constant expression
exactly when JLS 15.29 makes it one, and use its value wherever the JLS
does, including narrowing in an assignment context, case-label checks
and duplicate case labels.

`byte b = K;` with `static final int K = 10;` and `char c = 'a' + 1;`
must be accepted, and `byte b = 100 + 100;` rejected.

## REQ-9781

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

Vlie MUST apply the reachability, return and exception-checking rules of
JLS 14.22, 8.4.7 and 11.2 to every Java method, constructor, initializer
and lambda body, including those of member, local and anonymous classes.

An unreachable statement in an anonymous class's method was never
reported, because only top-level bodies were analyzed.

## REQ-9782

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/08-type-compatibility/LambdaReturnNotConvertible_poly_switch_lambda_negative.java,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a Java lambda expression or method reference isn't congruent with
the function type of its target, as JLS 15.27.3 and 15.13.2 define
congruence, Vlie MUST report an error.

The return values and the thrown types of a lambda body count toward
congruence, so `Supplier<Integer> s = () -> { return; };` and
`Runnable r = () -> { return 1; };` are rejected.

## REQ-9783

- class: functional
- status: approved
- revised: 2026-12-29
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/counterparts.rs]

The javac counterpart a Java code's descriptor and theme specification
name MUST be the diagnostic key javac 27 reports for the input that
code's rule describes.

The oracle pairs Vlie codes with javac keys through this mapping, so a
wrong counterpart either hides a disagreement or reports a false one:
J11005 named `infer.arg.length.mismatch` where javac reports
`arg.length.mismatch`.

## REQ-9784

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/module_path_resolution.rs,
  tests/crates/vlie-analysis-tests/tests/it/module_graph_readability.rs,
  crates/frontend/vlie-library-index/src/jdk_modules.rs]

When a module rule needs a fact Vlie doesn't have, a file with no
logical path, a name that doesn't resolve or a module whose descriptor
can't be read, the module analysis MUST NOT report that rule's
diagnostic for it.

A known unnamed compilation uses the JDK descriptors in its view. An
unattributed sibling source root in a named workspace with no module
path lacks a known module membership.

## REQ-9785

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/module_path_resolution.rs,
  tests/crates/vlie-analysis-tests/tests/it/module_graph_readability.rs,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_002.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotReadFromUnnamed_002.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_negative_001.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_compiled_into_patched_module_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_type_patched_by_another_compilation_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_name_obscured_by_variable_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_package_a_patch_archive_adds.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_package_a_patch_archive_adds_add_exports_negative.java,
  tests/diagnostics/java/04-visibility-and-access/PackageNotExportedToUnnamed_star_import_of_package_own_sources_hold_negative.java]

A type of a named module, project or JDK, MUST be visible from Java code
in the unnamed module only when the compilation resolves the module and
the module exports the package to all modules or to the unnamed module
through `--add-exports`, as JLS 7.7.5 and javac's strong encapsulation
require.

Classpath code using `sun.nio.ch.DirectBuffer` is rejected by javac 27,
because `java.base` doesn't export `sun.nio.ch`.

## REQ-9787

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedSemicolon_after_a_checked_expression.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_across_lines.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_before_a_missing_semicolon.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_missing_name_after_comma.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_missing_semicolon_past_an_error.java]

Vlie MUST NOT report a Java syntax error that javac 27's parser reports
after another syntax error whose position is the same or later.

javac's parser checks a few constructs only once it has read them whole,
so in `var a = 1,;` it reports `expected <identifier>` after the comma
first, and drops the `restricted.type.not.allowed.compound` it would
report at `var`, an earlier position. The position is the offset in the
file, so a compound declaration on the line after a syntax error is
reported even when it starts at a smaller column. A dropped error still
moves the position javac compares with, so in `var a = 1, b = 1 + );` it
reports the `;` missing before the `)` beside the error at the `)`.

## REQ-9789

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

The project comparison with javac MUST compile each module of a synced
project the way its build compiles it: the module's main and test
sources each with their own classpath, the modules they depend on, and,
for a module with a `module-info.java` descriptor, as that module.

A source file in a multi-module project cannot compile in isolation
because its imports reference sibling classes, upstream modules, and
external dependencies; compiling with a narrower setup causes
missing-environment failures to masquerade as missed Vlie diagnostics.

## REQ-9790

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

The project comparison with javac MUST pair each javac diagnostic with
Vlie's by file, line, and the compiler key named in the diagnostic's
descriptor, over javac's complete output with javac attributing past
errors and reporting every diagnostic without capping error or warning
counts.

One javac compiler key can correspond to multiple Vlie diagnostic codes,
and by default javac stops at its first failing phase and caps output at
its hundredth error where Vlie does not, so a per-code count or a capped
run cannot accurately measure diagnostic parity.

## REQ-9791

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

The project comparison with javac MUST classify and report any javac
diagnostic caused by the comparison harness's own setup—such as an
incomplete module path or missing build-generated sources—separately
from diagnostics that Vlie misses.

Mixing harness setup errors into Vlie's miss count causes environment
gaps, such as missing build-generated parser sources, to be misreported
as Vlie false negatives.

## REQ-9792

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

The project comparison with javac MUST compare each project twice: once
at javac's default lint set against Vlie's defaults, and once at
`-Xlint:all` against Vlie with every lint enabled.

Lints that are off by default can introduce warning false positives that
a default-only comparison run never exercises.

## REQ-9793

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- imposed: the owner's instruction of 2026-11-15
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/jdk.rs]

The repository MUST NOT hold the sources or the binaries of another
project that the project comparison with javac needs, such as a JDK, a
build tool or a corpus project.

The owner set this on 2026-11-15 when the comparison moved into the
repository, because the repository carries Vlie and nothing it only
borrows.

## REQ-9794

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/jdk.rs]

The project comparison with javac MUST run the javac version
`tests/oracle/reference.toml` pins and no other, obtaining that version
when it isn't installed.

A comparison run with whichever javac a machine has measures that javac,
so two machines' results differ for no reason in Vlie; the fixtures'
verdicts are recorded with the same pinned version.

## REQ-9795

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-11-15
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/jdk.rs]

The project comparison with javac MUST fetch each external dependency it
needs—such as a JDK or a corpus project—on demand into an untracked
local cache whenever the cache does not already hold it.

Because the repository does not vendor external projects, JDKs, or
corpus sources, fetching them on demand into a gitignored cache ensures
a clean checkout can still run the comparison without committing
third-party artifacts.

## REQ-9796

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/recovery.rs]

When a Maven module's effective Project Object Model (POM) configures
`maven-dependency-plugin` at the plugin level with a parameter
`build-classpath` reads, such as `includeArtifactIds`, the Maven sync
MUST take that module's classpath from its `dependency:tree`, each
artifact at its path in the local repository, and not from
`build-classpath`'s report.

Maven applies plugin-level configuration to every goal of the plugin,
the command line's included, and no command-line property overrides it.
jetty's three `test-jetty-eeN-osgi` modules filter `copy-dependencies`
to one war that way, so `build-classpath` reported that war alone, and
their tests lost Pax Exam, JUnit and OSGi: 606 setup lines.

## REQ-9797

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/pair.rs]

When javac reports two diagnostics of different keys on one line and one
Vlie code names both keys in its descriptor, the conformance oracle MUST
count the second as matched by that code's diagnostic on the line,
because javac follows one error with a second that the code already
states, such as `illegal.qual.not.icls` after
`qualified.new.of.static.class`; a second diagnostic of the same key
stays missed, because it may be an independent error.

## REQ-9798

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/pair.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/report.rs]

When javac reports a location a warning follows as a diagnostic of a key
of its own and Vlie gives that location as a related location of one
diagnostic, the conformance oracle MUST count javac's diagnostic as
matched when the related location holds its position and the Vlie
diagnostic answers javac's diagnostic of another key at its own
position, such as `possible.this.escape.location` beside
`possible.this.escape`, because both tools then state the same finding;
a related location never answers a second diagnostic of the key its own
diagnostic answers, which needs a Vlie diagnostic of its own.

## REQ-9808

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

When a compilation's model names a Java level the pinned javac doesn't
accept, above its own feature version or below 8,
`cargo xtask oracle --project` MUST compile it at the nearest level that
javac accepts and record in the report the level the model named and the
one it compiled at. javac exits with `CMDERR` on a `-source` newer than
its own release before it reads a file, which compares such a project
with nothing.

## REQ-9809

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/javac.rs,
  tests/crates/vlie-oracle-tests/tests/it/verdicts.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

When javac exits from a run of `cargo xtask oracle --project` without
compiling, with `CMDERR`, `SYSERR` or `ABNORMAL`, the comparison MUST
report that run as failed with javac's `error:` lines and keep the run's
whole javac output beside the report. javac prints a command-line error
as plain `error:` text even under `-XDrawDiagnostics`, so a run it
refused read as a run with no diagnostic.

## REQ-9901

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-project-tests/tests/it/trust_gate.rs]

When a directory one level below the root of a Maven project holds a
Maven reactor root of its own, a `pom.xml` that declares modules and no
parent, and no module of the outer reactor lies at or under that
directory, `vlie sync` MUST resolve that reactor with Maven and merge
its modules into the project model, provided the user has trusted the
outer root and the reactor has no VCS root of its own, or has trusted
that reactor's own root. Without either grant, `vlie sync` MUST NOT run
the reactor's Maven and MUST record the reactor as a build that didn't
sync.

guava builds its Android flavor from `android/pom.xml`, a reactor the
root `pom.xml` doesn't list, so its 1,590 Java files had no module and
the comparison never read them. The reactor is code in the repository
the user trusted, so it inherits that trust (REQ-0756, REQ-0758); one
with a VCS root of its own is another owner's checkout and needs a grant
of its own.

## REQ-9903

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_ownership.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply_placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/layout.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

A file under a source root that the build's Java compiler skips, by
Maven's `excludes` or `testExcludes` or by Gradle's source set filter or
compile task, MUST be outside the module that root belongs to in the
model `vlie sync` writes.

guava's `default-compile` excludes `module-info.java` and compiles at
Java 8, so a module that claimed the descriptor compiled as a module
javac refuses at 8, and every module downstream lost guava's classes:
31,449 setup lines.

A Maven compiler execution beyond the default ones that names source
roots and selects files in them with `<includes>` or `<excludes>` MUST
compile only those files, and the default compilations MUST keep the
roots it shares. Every compilation edge of the model `vlie sync` writes
MUST name a compilation of the same module. guava's `compile-java9`
includes only `module-info.java` of the root `main` compiles; taking the
whole root left `test` depending on a `main` the model no longer held,
and the model failed to load.

## REQ-9949

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-oracle-tests/tests/oracle_contracts/parse.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs]

The project comparison with javac MUST attribute each javac diagnostic
to the one source file javac reported it in, by the source's full path,
and never to another file of the run that shares its base name.

A run that compiles 300 files named `Example1.java` and gives each of
javac's diagnostics to all 300 counts every diagnostic of one file as a
miss in the other 299: on checkstyle, 46,305 of the 48,632 javac-only
lines at `-Xlint:all` were such copies, and on guava 1,163 of 1,179.

## REQ-9985

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/project.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_toolchains.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/toolchain.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/java_classpath_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/compiler_tests.rs,
  crates/workspace/vlie-project-model/src/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs]

The model `vlie sync` writes MUST give each compilation the home of the
Java Development Kit (JDK) whose javac the build compiles it with, where
the build picks one: a Gradle compile task's `javaCompiler` (or, without
a toolchain, the active fork's executable or Java home, falling back to
the running JVM), the Maven compiler plugin's `jdkToolchain` for its
`default-compile` or `default-testCompile` execution or for the plugin,
or the JDK `maven-toolchains-plugin` selects, matched against
`~/.m2/toolchains.xml` as Maven matches a version requirement. A Gradle
compilation at source level 8 or older with no `--release`, toolchain or
fork takes an installed JDK 8 in place of a newer JVM running Gradle,
because the Java EE packages JDK 11 removed, such as `javax.annotation`,
exist only on the platform of JDK 8.

error-prone compiles `check_api` with JDK 21's javac, in which
`Types.SignatureGenerator` is a static class, and the comparison, which
compiles it with javac 27 against JDK 27's classes, where the class is
inner, reports setup lines.

## REQ-9991

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compilations.rs]

The model `vlie sync` writes MUST give each compilation the class
directories compilers other than javac write for it, each with its
compiler: for Gradle each of a source set's class directories but its
Java compile task's (using `destinationDirectory` on Gradle 6.1 and
newer and `destinationDir` on older releases), named by its language
directory as `kotlinc`, `ajc`, `groovyc` or `scalac`, and for a Maven
module the Kotlin plugin builds, its output directory as `kotlinc`'s.

A Gradle source set with no Java or Kotlin source roots and an existing
class directory of a compiler whose sources Vlie does not analyze, or a
compile task with sources writing a declared unanalyzed class output,
MUST retain its compilation identity, class outputs, and classpath,
including when other compilations read its source-set archive or class
directory. Generation failures MUST reach the compilation and its
dependents even if no class directory was written.

pmd's tests call `pmd-lang-test`'s Kotlin classes, micronaut's `http`
module calls `ContinuationArgumentBinder.kt`, and `spring-aspects` calls
the aspects ajc compiles, so a comparison that knew only javac's output
reported 1,345 setup lines across the three projects.

## REQ-9993

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/sync_core_api/resolve.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs]

When a compilation's model names a class directory of a compiler whose
sources Vlie doesn't analyze, any compiler but javac, kotlinc, and kapt,
Vlie MUST read that directory's classes on the classpath of that
compilation and of each compilation that compiles against it.

`spring-aspects` declares its aspects in `.aj` files, which Vlie doesn't
parse, and its Java code calls `AnnotationCacheAspect.aspectOf()`, so
without ajc's classes every such call is unresolved in the editor
although the build compiles it.

## REQ-9995

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/java_classpath_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kmp_exports.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_tests.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/wire.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/recovery.rs]

The model `vlie sync` writes MUST give each compilation its classpath in
the order the build passes it to javac, each entry an archive of the
model's pool or a compilation of a module: for Gradle the compile task's
`classpath`, and for Maven the module's own main classes first for its
tests, then `dependency:build-classpath`'s list with each reactor module
in its place.

For a Kotlin Multiplatform producer, each consumer source set's entry
MUST name the producer compilation of the variant that source set
compiles against: a shared source set the root source set that owns the
metadata archive (`commonMain`, else the first source set by name that
has no parent among the target's), a JVM source set the JVM compilation,
and an Android source set the Android variant's compilation. Gradle
custom outgoing archives that package one source set's class output MUST
name that source set's compilation. Other custom outgoing archives MUST
remain binary classpath entries. Android Kotlin compilations MUST read
the compiler-selected artifact variant, preserve resolved artifacts and
their coordinates when other entries fail, and read the compile
configuration if the compiler libraries are empty.

Gradle sync MUST schedule direct non-compile producers of task-backed
Kotlin libraries before model extraction in the same Gradle invocation,
including providers nested in callable file collections. It MUST
preserve the resolved entries and report producer failures while
allowing independent producers and model extraction to proceed.
Configuration and artifact-view build dependencies and compiler task
prerequisites MUST remain outside classpath preparation.

javac reads the first copy of a class the class path holds. guava's
tests read `PublicSuffixPatterns` from the `guava` module, which the
build lists before `java-allocation-instrumenter`, a jar that bundles an
older copy; a comparison that put every jar before the modules read the
jar's and reported 16 setup lines.

## REQ-9998

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests: [tests/crates/vlie-oracle-tests/tests/oracle_contracts/pair.rs,
  tests/crates/vlie-oracle-tests/tests/oracle_contracts/parse.rs]

The javac examples comparison MUST count a javac diagnostic that has no
source position, printed with no file or at line 0 of a file, as a line
of its own that a Vlie diagnostic of a code naming its key matches
wherever the Vlie diagnostic is, a compilation-level one included.

A position-less diagnostic listed only by its key, as `unattributed`
listed them, never counts as matched or missed, so a code for it could
not move the figures. javac gives such a line no place to compare, and
it sometimes loses the place of a diagnostic it gives one elsewhere,
such as `cant.access` for a bad class file a processor generates in a
later round.
