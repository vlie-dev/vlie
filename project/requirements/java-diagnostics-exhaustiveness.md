---
artifact: requirements
topic: java-diagnostics-exhaustiveness
revised: 2026-12-29
---

# Java Diagnostics Exhaustiveness requirements

## REQ-5050

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/MixedSwitchStyles_arrow_then_colon_switch_expression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpressionJdk_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_generic_record.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_multi_label.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_nested_record.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_nongeneric_sealed.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_record_product.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_sealed_generic.java]

When the unguarded labels of a switch expression over a resolved
selector leave a value uncovered by the type coverage and pattern-set
reduction rules of JLS 14.11.1.1, the flow analysis MUST report J22001
NonExhaustiveSwitchExpression at the `switch`, because javac 27 reports
`compiler.err.not.exhaustive.details` there, javac 25's
`compiler.err.not.exhaustive` (JLS 15.28.1). Coverage includes
individual labels of a multi-label case, applicable sealed subtypes,
complete enum constant sets, and record patterns reduced componentwise
using substituted component types. A constant-`true` guard contributes
coverage, as does a `default` label.

## REQ-5051

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-tests/tests/it/java_switch_coverage_bounds.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/java_switch_enhancement.rs,
  tests/crates/vlie-inference-branch-coverage-tests/src/java_switches.rs,
  tests/diagnostics/java/22-exhaustiveness/CaseConstantIncompatibleWithSelector.java,
  tests/diagnostics/java/22-exhaustiveness/EmptyEnhancedSwitchNormalCompletion.java,
  tests/diagnostics/java/22-exhaustiveness/Exhaustiveness22_ok.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_ok.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_nested_record.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_pattern_nongeneric_sealed.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_generic_and_local_selectors.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_generic_and_local_selectors_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_multi_param_generic_record.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_multi_param_generic_record_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_raw_generic_record_compound_selectors.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchStatement_raw_generic_record_compound_selectors_negative.java]

When an enhanced switch statement, one with a pattern or `null` label or
a selector type no constant switch takes, leaves a value of its resolved
selector uncovered under the same coverage rules as REQ-5050, the flow
analysis MUST report J22002 NonExhaustiveSwitchStatement at the
`switch`, because javac 27 reports
`compiler.err.not.exhaustive.statement.details` there, javac 25's
`compiler.err.not.exhaustive.statement` (JLS 14.11.1.1).

## REQ-5052

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/Exhaustiveness22_ok.java,
  tests/diagnostics/java/22-exhaustiveness/PatternDominated.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels_negative.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_selectors.java]

When a case's resolved type pattern is a subtype of an earlier unguarded
type pattern in the same switch, the flow analysis MUST report J22003
PatternDominated.

## REQ-5053

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-cfg-tests/tests/it/java_switch_coverage_bounds.rs,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_arrow_then_colon_switch_expression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_unresolved_selector_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression_unresolved_permits_negative.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpressionJdk_negative.java]

When a switch selector's type is unresolved, its sealed hierarchy is
incomplete, or its coverage analysis exhausts the bounded reduction work
budget, the flow analysis MUST NOT report J22001 or J22002 for that
switch.

## REQ-5381

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_case_default_before_release_21.java,
  tests/diagnostics/java/22-exhaustiveness/DuplicateDefaultLabel.java,
  tests/diagnostics/java/22-exhaustiveness/DuplicateDefaultLabel_second_default_release_17.java]

When a switch has a second `default` label, written alone or in
`case null, default`, the syntax analysis MUST report J22005
DuplicateDefaultLabel at that `default`, because javac 25 reports
`compiler.err.duplicate.default.label` there (Java Language
Specification 14.11.1). A default inside a case label list MUST NOT
contribute a label when the pattern-switch feature is unavailable.

## REQ-5382

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_selectors.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_selectors_negative.java]

When an unguarded type pattern of a switch matches every value of the
selector, its type being a supertype of the selector type's erasure, and
an earlier label of the switch is such a pattern too, type inference
MUST report J22006 DuplicateUnconditionalPattern at the later pattern,
because javac 25 reports `compiler.err.duplicate.unconditional.pattern`
there (Java Language Specification 14.11.1).

## REQ-5383

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_selectors.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_selectors_negative.java]

When a switch has both a `default` label and an unguarded type pattern
that matches every value of the selector, type inference MUST report
J22007 UnconditionalPatternAndDefault at whichever of the two comes
later, because javac 25 reports
`compiler.err.unconditional.pattern.and.default` there (Java Language
Specification 14.11.1).

## REQ-5384

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When the guard of a case is a constant expression whose value is
`false`, type inference MUST report J22008 FalseConstantGuard at the
guard, because javac 25 reports
`compiler.err.guard.has.constant.expression.false` there (Java Language
Specification 14.11.1).

## REQ-5386

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a case whose first label is a pattern has more labels and one of
its patterns declares a variable, or a colon-form group whose first
label is a pattern that declares a variable has no statements while a
later group has some, the syntax analysis MUST report J22010
FallthroughFromPattern at the second label or at the pattern, because
javac 25 reports `compiler.err.flows.through.from.pattern` there (Java
Language Specification 14.11.1).

## REQ-5387

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_constant_default_before_release_21.java,
  tests/diagnostics/java/22-exhaustiveness/InvalidCaseLabelCombination.java,
  tests/diagnostics/java/22-exhaustiveness/InvalidCaseLabelCombination_negative.java]

When a case label list puts anything but `default` after a leading
`null`, a pattern or `null` after a leading constant, or a constant or
`null` after a leading pattern, the syntax analysis MUST report J22011
InvalidCaseLabelCombination at the first such label, because javac 25
reports `compiler.err.invalid.case.label.combination` there (Java
Language Specification 14.11.1). A case label list containing `default`
MUST NOT report the combination error when pattern switch is
unavailable.

## REQ-5388

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels.java]

When a case label of a switch whose selector is a reference type other
than an enum, `String` or a box of an integral type names a variable
that is no constant and no enum constant, and its type converts to the
selector type, type inference MUST report J22012
PatternOrEnumConstantRequired at the label, because javac 25 reports
`compiler.err.pattern.or.enum.req` there (Java Language Specification
14.11.1).

## REQ-5389

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels_negative.java]

When a constant case label of a switch whose selector is a reference
type other than an enum, `String` or a box of an integral type converts
to the selector type by boxing or widening but its boxed type is not the
selector type, type inference MUST report J22013
CaseConstantIncompatibleWithSelector at the label, naming both types,
because javac 25 reports `compiler.err.constant.label.not.compatible`
there (Java Language Specification 14.11.1).

## REQ-5390

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When the target release is below Java 21 and a case label of a switch
over an enum names one of its constants qualified by a type, type
inference MUST report J22014 QualifiedEnumCaseLabel at the label,
because javac 25 reports
`compiler.err.enum.label.must.be.unqualified.enum` there (Java Language
Specification 14.11.1).

## REQ-5391

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When a case label of a switch over an enum names a variable of the enum
type that is not one of its constants, type inference MUST report J22015
EnumCaseLabelNotConstant at the label, because javac 25 reports
`compiler.err.enum.label.must.be.enum.constant` there (Java Language
Specification 14.11.1).

## REQ-5392

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a switch expression has no case at all, the syntax analysis MUST
report J22016 EmptySwitchExpression at its `switch`, because javac 25
reports `compiler.err.switch.expression.empty` there (Java Language
Specification 15.28.1).

## REQ-5393

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels.java]

When a case label of a switch over `char`, `byte`, `short`, `int`, a box
of one or `String` names a variable that is no constant and whose type
fits the selector, type inference MUST report J22017
NonConstantCaseLabel at the label, because javac 25 reports
`compiler.err.const.expr.req` there for an integral selector and
`compiler.err.string.const.req` for a `String` one (Java Language
Specification 14.11.1, 15.29).

## REQ-5483

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java switch over a `boolean` or `Boolean` selector has a
`default` label after unguarded `true` and `false` labels, the inference
MUST report J22018 DefaultAndBothBooleanValues at the `default`, because
the two labels cover every value already (Java Language Specification
14.11.1) and javac 25 reports
`compiler.err.default.and.both.boolean.values` there, with preview
features on or off.

## REQ-5484

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a Java switch over a `boolean` or `Boolean` selector, compiled with
preview features on, has an unguarded `boolean` type pattern after
unguarded `true` and `false` labels, the inference MUST report J22019
UnconditionalPatternAndBothBooleanValues at the pattern, because the two
labels cover every value already (Java Language Specification 14.11.1)
and javac 25 reports
`compiler.err.unconditional.pattern.and.both.boolean.values` there.
Without preview features javac attributes no primitive pattern, so the
rule doesn't apply.

## REQ-5540

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/MixedSwitchStyles_arrow_then_colon_switch_expression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpression.java,
  tests/diagnostics/java/22-exhaustiveness/NonExhaustiveSwitchExpressionJdk_negative.java]

When a switch's selector is an enum one of whose constants has a class
body, the exhaustiveness check MUST read the selector's domain as the
enum's constants and not as a sealed type's permitted subtypes, so a
switch with a case for every constant reports no J22001 or J22002,
because the constant bodies make the enum sealed
(`Check.implicitEnumFinalFlag`) without making its values anything but
its constants, which `Flow`'s `exhausts` reads from the enum's members
whatever its flags.

## REQ-6817

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/22-exhaustiveness/QualifiedEnumCaseLabel.java,
  tests/diagnostics/java/22-exhaustiveness/QualifiedEnumCaseLabel_force_preview.java,
  tests/diagnostics/java/22-exhaustiveness/QualifiedEnumCaseLabel_force_preview_enabled_negative.java]

When a module compiles with `-XDforcePreview` and without
`--enable-preview`, a label of a switch over an enum that names one of
its constants with a qualifier MUST fire J22014 QualifiedEnumCaseLabel
at any release, because javac 25's `Attr` sets `allowPatternSwitch` only
when preview is enabled or `Preview.isPreview(PATTERN_SWITCH)` is false,
and `Attr.handleSwitch` reports
`compiler.err.enum.label.must.be.unqualified.enum` for a qualified enum
label whenever `allowPatternSwitch` is false.

## REQ-6831

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/diagnostics/java/22-exhaustiveness/DuplicateCaseLabel_constantExpression.java,
  tests/diagnostics/java/22-exhaustiveness/DuplicateCaseLabel_constants.java,
  tests/diagnostics/java/22-exhaustiveness/DuplicateCaseLabel_distinct_escapes_negative.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels.java,
  tests/diagnostics/java/22-exhaustiveness/SwitchLabels_compound_constant_labels_negative.java]

A `case` label of a switch whose value an earlier label of the same
switch already has, compared as constant values, enum constants or
`null`, MUST fire J22004 DuplicateCaseLabel at the later label, because
javac 25's `Attr.handleSwitch` reports
`compiler.err.duplicate.case.label` at a label whose constant, enum
constant or `null` it has already seen (JLS 14.11.1).

## REQ-6848

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/22-exhaustiveness/FallthroughToPattern.java,
  tests/diagnostics/java/22-exhaustiveness/FallthroughToPattern_flow_decides.java,
  tests/diagnostics/java/22-exhaustiveness/FallthroughToPattern_group_never_completes_negative.java]

When a colon-form case has statements, its first label is a pattern, and
that pattern or the case's guard declares a variable, flow analysis MUST
report J22009 FallthroughToPattern at that pattern if the case before it
has no statements or can complete normally by JLS 14.22, because javac
25's `Check.checkSwitchCaseStructure` reports
`compiler.err.flows.through.to.pattern` there from each case's
`completesNormally`, which `Flow.aliveAfter` computes (Java Language
Specification 14.11.1).
