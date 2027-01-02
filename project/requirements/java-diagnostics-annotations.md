---
artifact: requirements
topic: java-diagnostics-annotations
revised: 2026-12-31
---

# Java Diagnostics Annotations requirements

## REQ-4850

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_cycles.rs,
  tests/diagnostics/java/15-annotations/CyclicAnnotationElement.java,
  tests/diagnostics/java/15-annotations/CyclicAnnotationElement_branching_scc.java,
  tests/diagnostics/java/15-annotations/CyclicAnnotationElement_array.java,
  tests/diagnostics/java/15-annotations/CyclicAnnotationElement_002.java]

When an `@interface` element's type or array component type leads,
directly or through other annotation element types, back to the
enclosing annotation type, the semantic analysis MUST report J15001
CyclicAnnotationElement only on the earliest-declared member of the
cyclic component by file path and then by source position, on each
direct self-referential element and each element whose target starts a
previously unvisited cyclic branch back to that member (exploring each
branch's full non-owner reachable subgraph before checking later
elements), matching javac 25.

## REQ-4851

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_targets.rs,
  tests/diagnostics/java/15-annotations/AnnotationNotApplicable.java,
  tests/diagnostics/java/15-annotations/AnnotationNotApplicable_002.java,
  tests/diagnostics/java/15-annotations/ShadowedMetaAnnotations_negative.java,
  tests/diagnostics/java/15-annotations/AnnotationNotApplicable_type_use_inferred.java,
  tests/diagnostics/java/15-annotations/AnnotationNotApplicable_empty_target.java,
  tests/diagnostics/java/15-annotations/AnnotationNotApplicable_003.java]

When an annotation whose type is a local `@interface` with an explicit
`@Target` is applied to a classifiable declaration kind its targets do
not admit, the semantic analysis MUST report J15002
AnnotationNotApplicable. `TYPE_USE` admits declarations with a type that
it can annotate, excluding void methods, packages, modules and inferred
variables (except `var` lambda parameters through Java 19). An
explicitly empty `@Target({})` permits no declaration kind.

## REQ-4852

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_checks_past_a_syntax_error.java,
  tests/diagnostics/java/15-annotations/AnnotationMissingElementValue.java,
  tests/diagnostics/java/15-annotations/AnnotationMissingElementValue_002.java,
  tests/diagnostics/java/15-annotations/AnnotationMissingElementValue_003.java]

When a use of a local `@interface` supplies no value for one or more
elements that declare no `default`, the semantic analysis MUST report
J15003 AnnotationMissingElementValue once, at the annotation's name,
naming every such element, because javac 25 reports one
`compiler.err.annotation.missing.default.value` for a single element and
one `compiler.err.annotation.missing.default.value.1` for several (JLS
9.7.1).

## REQ-4853

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_constants.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/diagnostics/java/15-annotations/AnnotationDeclarations_local_switch_and_clashing_elements.java,
  tests/diagnostics/java/15-annotations/AnnotationValueWrongType.java,
  tests/diagnostics/java/15-annotations/AnnotationValueWrongType_002.java,
  tests/diagnostics/java/15-annotations/AnnotationValueWrongType_wraparound_and_unicode_boundaries.java,
  tests/diagnostics/java/15-annotations/AnnotationValueWrongType_signed_integral_array.java,
  tests/diagnostics/java/15-annotations/AnnotationValueWrongType_003.java]

When a literal annotation value or an expression made from literals is
not assignable under Java assignment conversion to its element's
primitive or `String` type, or a nested annotation is the value of an
element whose type is neither an annotation interface nor an array, for
an annotation interface declared in source, the semantic analysis MUST
report J15004 AnnotationValueWrongType at the value, because javac 25
reports `compiler.err.prob.found.req` for the incompatible value and
`compiler.err.annotation.not.valid.for.type` for the nested annotation
there (JLS 9.7.1).

## REQ-4854

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/15-annotations/AnnotationDeclarations_local_switch_and_clashing_elements.java,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation_unnamed_pattern_negative.java,
  tests/diagnostics/java/15-annotations/NotAnAnnotationType.java,
  tests/diagnostics/java/15-annotations/NotAnAnnotationType_002.java]

When the whole name of an `@X` usage, resolved in class scope, names a
type that is not an annotation interface, the semantic analysis MUST
report J15005 NotAnAnnotationType.

## REQ-4855

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_targets.rs,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation.java,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation_002.java,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation_shadowed_meta.java,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation_declaration_heads.java,
  tests/diagnostics/java/15-annotations/InvalidRepeatableAnnotation_003.java]

When one declaration's annotations (including those at the head of a
type parameter or record component), or the annotations on one type,
carry two or more uses that resolve to the same local `@interface` type,
the semantic analysis MUST report J15006 InvalidRepeatableAnnotation on
the second and each later use when the type lacks `@Repeatable`, and on
the first use when it is `@Repeatable` but its containing annotation
interface has an element other than `value()` without a default, because
javac 25 reports `compiler.err.duplicate.annotation.missing.container`
and `compiler.err.duplicate.annotation.invalid.repeated` there (JLS
9.6.3, 9.7.5).

## REQ-4856

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/diagnostics/java/15-annotations/InvalidAnnotationElementShape.java,
  tests/diagnostics/java/15-annotations/InvalidAnnotationElementShape_003.java]

When an `@interface` element declares formal parameters, type
parameters, or a `throws` clause, the semantic analysis MUST report
J15007 InvalidAnnotationElementShape.

## REQ-4857

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/diagnostics/java/15-annotations/PackageAnnotationOutsidePackageInfo.java,
  tests/diagnostics/java/15-annotations/PackageAnnotationOutsidePackageInfo_package_info_negative.java]

An annotated package declaration in a file other than
`package-info.java` MUST report J15008
PackageAnnotationOutsidePackageInfo, because JLS 7.4.1 lets a host
system confine package annotations to `package-info.java`, and javac 25
rejects one elsewhere with
`compiler.err.pkg.annotations.sb.in.package-info.java`.

## REQ-4858

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/diagnostics/java/15-annotations/AnnotationDeclarations_local_switch_and_clashing_elements.java,
  tests/diagnostics/java/15-annotations/LocalAnnotationInterface.java,
  tests/diagnostics/java/15-annotations/LocalAnnotationInterface_indirect_and_member_types.java,
  tests/diagnostics/java/15-annotations/LocalAnnotationInterface_member_negative.java]

An annotation interface declared in a block or as a member of a directly
or indirectly local or anonymous class MUST report J15009
LocalAnnotationInterface, because javac rejects these declarations with
`compiler.err.annotation.decl.not.allowed.here`.

## REQ-4859

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/diagnostics/java/15-annotations/AnnotationInterfaceTypeParameters.java,
  tests/diagnostics/java/15-annotations/LocalAnnotationInterface_indirect_and_member_types.java,
  tests/diagnostics/java/15-annotations/AnnotationInterfaceTypeParameters_plain_negative.java]

An annotation interface declaring type parameters MUST report J15010
AnnotationInterfaceTypeParameters, because JLS 9.6 gives an annotation
interface no type parameters, and javac 25 rejects them with
`compiler.err.intf.annotation.cant.have.type.params`.

## REQ-4860

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/15-annotations/FunctionalInterfaceSubstitutedDefault.java,
  tests/diagnostics/java/15-annotations/InvalidFunctionalInterfaceAnnotation.java,
  tests/diagnostics/java/15-annotations/InvalidFunctionalInterfaceAnnotation_single_abstract_method_negative.java,
  tests/diagnostics/java/15-annotations/InvalidFunctionalInterfaceAnnotation_local_interfaces.java,
  tests/diagnostics/java/15-annotations/InvalidFunctionalInterfaceAnnotation_distinct_substituted_signatures.java]

A type declaration annotated `@FunctionalInterface` that is no
functional interface MUST report J15011
InvalidFunctionalInterfaceAnnotation, because JLS 9.6.4.9 makes the
annotation a compile-time error on a class, an enum, a record, an
annotation interface or an interface without exactly one abstract method
(JLS 9.8), and javac 25 rejects it with
`compiler.err.bad.functional.intf.anno.1`.

## REQ-4861

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/15-annotations/DuplicateAnnotationMemberValue.java,
  tests/diagnostics/java/15-annotations/DuplicateAnnotationMemberValue_distinct_elements_negative.java]

An annotation use giving one element a value twice MUST report J15012
DuplicateAnnotationMemberValue, because JLS 9.7.1 allows each element
one value, and javac 25 rejects the second with
`compiler.err.duplicate.annotation.member.value`.

## REQ-4862

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/15-annotations/RepeatedAnnotationTarget.java,
  tests/diagnostics/java/15-annotations/RepeatedAnnotationTarget_distinct_targets_negative.java]

A `@Target` annotation listing one element kind twice MUST report J15013
RepeatedAnnotationTarget, because JLS 9.6.4.1 makes a repeated kind a
compile-time error, and javac 25 rejects it with
`compiler.err.repeated.annotation.target`.

## REQ-4863

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/diagnostics/java/15-annotations/InvalidAnnotationMemberType.java,
  tests/diagnostics/java/15-annotations/LocalAnnotationInterface_indirect_and_member_types.java,
  tests/diagnostics/java/15-annotations/InvalidAnnotationMemberType_void_dimensions.java,
  tests/diagnostics/java/15-annotations/InvalidAnnotationMemberType_allowed_types_negative.java]

An annotation interface element whose return type is none of a primitive
type, `String`, `Class` or one of its parameterizations, an enum class,
an annotation interface, or a one-dimensional array of one of them MUST
report J15014 InvalidAnnotationMemberType, because JLS 9.6.1 allows only
those, and javac 25 rejects any other with
`compiler.err.invalid.annotation.member.type`.

## REQ-4864

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/diagnostics/java/15-annotations/AnnotationDeclarations_local_switch_and_clashing_elements.java,
  tests/diagnostics/java/15-annotations/AnnotationMemberClash.java,
  tests/diagnostics/java/15-annotations/AnnotationMemberClash_protected_object.java,
  tests/diagnostics/java/15-annotations/AnnotationMemberClash_other_names_negative.java]

An annotation interface element whose signature is that of a public or
protected method of `Object` or of `java.lang.annotation.Annotation`
MUST report J15015 AnnotationMemberClash, because JLS 9.6.1 forbids the
clash, and javac 25 rejects it with
`compiler.err.intf.annotation.member.clash`.

## REQ-4867

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_catch_foreach_resource.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_lambda_param.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_nowarn_negative.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_lambda_param_shadowed_negative.java]

When `@java.lang.Deprecated` annotates a local variable, including one a
`for` statement, an enhanced `for` statement or a `try`-with-resources
declares, a formal or lambda parameter, or an exception parameter, the
semantic analysis MUST report the warning J15017
IneffectiveDeprecatedAnnotation at each variable's name, in javac's lint
category `deprecation`, off by default, because javac 25 reports
`compiler.warn.deprecated.annotation.has.no.effect` there under
`-Xlint:deprecation` (JLS 9.6.4.6). The warning is not mandatory, so
`-nowarn` turns it off (REQ-1292).

## REQ-4868

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-9720]

When `@SafeVarargs` annotates a method or constructor whose varargs
element type is reifiable, the CST validator MUST report the warning
J15018 RedundantSafeVarargs at the method's or constructor's name, in
javac's lint category `varargs`, off by default, because javac 25
reports `compiler.warn.varargs.redundant.trustme.anno` there under
`-Xlint:varargs` (JLS 4.7, 9.6.4.7).

## REQ-5359

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a source annotation interface is `@Repeatable` with a containing
annotation interface declared in source that declares no `value()`
element, the semantic analysis MUST report J15019
RepeatableContainerWithoutValue at the `@Repeatable` annotation and at
each use of a repeated annotation of the interface, because javac 25
reports `compiler.err.invalid.repeatable.annotation.no.value` at both
(JLS 9.6.3).

## REQ-5360

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a source annotation interface is `@Repeatable` with a containing
annotation interface declared in source whose `value()` element doesn't
return an array of the repeatable interface, the semantic analysis MUST
report J15020 RepeatableContainerValueType at the `@Repeatable`
annotation and at each use of a repeated annotation of the interface,
because javac 25 reports
`compiler.err.invalid.repeatable.annotation.value.return` at both (JLS
9.6.3).

## REQ-5361

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a source annotation interface is `@Repeatable` with a containing
annotation interface declared in source whose `value()` is valid but
which declares another element without a default, the semantic analysis
MUST report J15021 RepeatableContainerElementWithoutDefault once at the
`@Repeatable` annotation, naming the last such element, because javac 25
reports `compiler.err.invalid.repeatable.annotation.elem.nondefault`
there (JLS 9.6.3).

## REQ-5362

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a source annotation interface is `@Repeatable` with a containing
annotation interface declared in source whose retention, `CLASS` when it
declares no `@Retention`, is shorter than the repeatable interface's,
the semantic analysis MUST report J15022 RepeatableContainerRetention at
the `@Repeatable` annotation, because javac 25 reports
`compiler.err.invalid.repeatable.annotation.retention` there (JLS
9.6.3).

## REQ-5363

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a source annotation interface is `@Repeatable` with a containing
annotation interface declared in source that applies to a kind of
program element the repeatable interface doesn't cover, where an
interface without `@Target` applies to every declaration context but a
type parameter's and a type use covers a type, an annotation interface
and a type parameter, the semantic analysis MUST report J15023
RepeatableContainerTarget at the `@Repeatable` annotation, because javac
25 reports
`compiler.err.invalid.repeatable.annotation.incompatible.target` there
(JLS 9.6.3, 9.6.4.1).

## REQ-5364

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When a `@Documented` source annotation interface is `@Repeatable` with a
containing annotation interface declared in source that isn't
`@Documented`, the semantic analysis MUST report J15024
RepeatableContainerNotDocumented at the `@Repeatable` annotation,
because javac 25 reports
`compiler.err.invalid.repeatable.annotation.not.documented` there (JLS
9.6.3).

## REQ-5365

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When an `@Inherited` source annotation interface is `@Repeatable` with a
containing annotation interface declared in source that isn't
`@Inherited`, the semantic analysis MUST report J15025
RepeatableContainerNotInherited at the `@Repeatable` annotation, because
javac 25 reports
`compiler.err.invalid.repeatable.annotation.not.inherited` there (JLS
9.6.3).

## REQ-5366

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs]

When an annotation of a repeatable source annotation interface with a
valid source container is repeated on one declaration that also carries
an annotation of the container, the semantic analysis MUST report J15026
RepeatedAnnotationWithContainer at the container annotation, because
javac 25 reports
`compiler.err.invalid.repeatable.annotation.repeated.and.container.present`
there (JLS 9.7.5).

## REQ-5367

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_repeatable.rs,
  tests/diagnostics/java/15-annotations/RepeatableContainerNotApplicable_type_use_inferred.java]

When an annotation of a repeatable source annotation interface with a
valid source container is repeated on a declaration of a kind the
container doesn't apply to, or on a type when the container isn't
applicable in type contexts, the semantic analysis MUST report J15027
RepeatableContainerNotApplicable at the first repeated annotation,
because javac 25 reports
`compiler.err.invalid.repeatable.annotation.not.applicable` on a
declaration and
`compiler.err.invalid.repeatable.annotation.not.applicable.in.context`
on a type there (JLS 9.7.5). As javac does, defer synthesized container
applicability on record component declarations; a type annotation within
a component still uses the type-context rule.

## REQ-5368

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_constants.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_scopes.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_callable_and_local_fields.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_inferred_lambda_anonymous_fields.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_local.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_local_negative.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_operators_casts_and_div_zero.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_local_shadow_negative.java]

When the value of a primitive or `String` element of a source annotation
interface is `null`, reads a field that is not a constant variable, or
reads a non-`final` local variable or a parameter, including a callable
header parameter visible in its annotations—alone or as an operand—and
the resulting value converts to the element's type by assignment
conversion, semantic analysis MUST report J15028
NonConstantAnnotationValue at the value, because none of these is a
constant variable (JLS 4.12.4, 9.7.1, 15.29) and javac 25 reports
`compiler.err.attribute.value.must.be.constant` there. For example,
`int count = 2; @A(count) int x;` reports J15028, whereas
`final int one = 1; @A(one) int x;` does not.

## REQ-5369

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs]

When the value of an element of a source annotation interface, other
than an annotation-typed element, contains a method call, an object
creation, a lambda, a method reference, an assignment, an increment or
decrement, an `instanceof`, a `switch` expression or an array access,
the semantic analysis MUST report J15029 AnnotationValueNotAllowed at
the value, because javac 25 reports
`compiler.err.expression.not.allowable.as.annotation.value` there (JLS
9.7.1).

## REQ-5370

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs]

When the value of a `Class` element of a source annotation interface has
type `Class` but is no class literal, such as a field of type `Class`, a
parenthesized class literal or a conditional of class literals, the
semantic analysis MUST report J15030 AnnotationValueNotClassLiteral at
the value, because javac 25 reports
`compiler.err.annotation.value.must.be.class.literal` there (JLS 9.7.1).

## REQ-5371

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs]

When the value of an enum-typed element of a source annotation interface
names a field of the enum's type that is no enum constant, the semantic
analysis MUST report J15031 AnnotationValueNotEnumConstant at the value,
because javac 25 reports
`compiler.err.enum.annotation.must.be.enum.constant` there (JLS 9.7.1).

## REQ-5372

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs]

When the value of an annotation-typed element of a source annotation
interface, or of an element of an array of one, is no annotation, the
semantic analysis MUST report J15032 AnnotationValueNotAnnotation at the
value, because javac 25 reports
`compiler.err.annotation.value.must.be.annotation` there (JLS 9.7.1).

## REQ-5373

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs]

When the value of an element of a source annotation interface is an
array creation expression, the semantic analysis MUST report J15033
ArrayCreationInAnnotation at it, because javac 25 reports
`compiler.err.new.not.allowed.in.annotation` there (JLS 9.7.1).

## REQ-5374

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs]

When the value of an element of a source annotation interface whose type
is no array is an element value array initializer or an array creation
expression, the semantic analysis MUST report J15034
AnnotationArrayForNonArrayElement at the value, because javac 25 reports
`compiler.err.annotation.value.not.allowable.type` there (JLS 9.7.1).

## REQ-5375

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_elements.rs]

When an element-value pair of an annotation names an element that its
source annotation interface doesn't declare, the semantic analysis MUST
report J15035 UnknownAnnotationElement at the name, because javac 25
reports `compiler.err.cant.resolve.location.args` there, or
`compiler.err.no.annotation.member` when the name is a method the
interface inherits from `Object` or `Annotation` (JLS 9.7.1).

## REQ-5376

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-7200]

When an annotation interface declaration has an `extends` clause, the
CST validator MUST report J15036 AnnotationInterfaceExtends at its first
type, because javac 25 reports
`compiler.err.cant.extend.intf.annotation` there (JLS 9.6).

## REQ-5377

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-7200]

When a method of a class, an enum, a record or an interface that is no
annotation interface declares a default value, the CST validator MUST
report J15037 DefaultValueOutsideAnnotationInterface at the method's
name, because javac 25 reports
`compiler.err.default.allowed.in.intf.annotation.member` there (JLS
9.6.2).

## REQ-5378

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-7200]

When an annotation stands ahead of a record pattern, the CST validator
MUST report J15038 AnnotatedRecordPattern at the annotation, as an error
that fails the parse, because javac 25's parser reports
`compiler.err.record.patterns.annotations.not.allowed` there and
attributes nothing (JLS 14.30.1).

## REQ-5420

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_type_use.rs]

When an annotation of a source annotation interface whose targets lack
`TYPE_USE`, including one with no `@Target`, stands in a type context,
such as a type argument, an array dimension or the type of an object
creation, and modifies no declaration, the semantic analysis MUST report
J15040 TypeAnnotationNotApplicable at the annotation, because javac 25
reports `compiler.err.annotation.type.not.applicable.to.type` there (JLS
9.6.4.1, 9.7.4).

## REQ-5421

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_type_use.rs]

When a field, method, parameter or local variable declaration is
modified by an annotation of a source annotation interface that applies
only as a type annotation there, and its declared type is written
`Outer.Inner` with `Outer` a type and `Inner` a static member type of
it, the semantic analysis MUST report J15041 InadmissibleTypeAnnotation
once, at the first such annotation, because javac 25 reports
`compiler.err.type.annotation.inadmissible` there (JLS 9.7.4).

## REQ-5422

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]

When an annotation's element value array initializer opens with a comma
followed by anything but its closing brace, the parser MUST report
J15042 MissingAnnotationArrayElement at the token after the comma,
because javac 25's parser reports
`compiler.err.annotation.missing.element.value` there; `{,}` alone is an
empty initializer (JLS 9.7.1).

## REQ-5628

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation.java,
  tests/diagnostics/java/04-visibility-and-access/AuxiliaryClassUse_annotation_negative.java]

When an annotation's name, on a declaration, a parameter, a type use or
the package declaration of a `package-info.java`, resolves to a
top-level annotation interface whose name differs from the name of the
other source file that declares it, the semantic analysis MUST report
the warning J04007 AuxiliaryClassUse at the annotation's name, because
javac 25's `Attr.checkIdInternal` attributes an annotation's name as a
type and `Check.checkForBadAuxiliaryClassAccess` reports
`compiler.warn.auxiliary.class.accessed.from.outside.of.its.source.file`
there under `-Xlint:auxiliaryclass`.

`@Marker` in `U.java`, with `@interface Marker {}` declared in `Y.java`,
gets the warning at `Marker`, and `@p.Marker` gets it at `.Marker`.

## REQ-5720

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_boundaries.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_imports_and_ineffective.rs,
  tests/diagnostics/java/15-annotations/PackageAnnotationOutsidePackageInfo.java,
  tests/diagnostics/java/15-annotations/PackageAnnotationOutsidePackageInfo_package_info_negative.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation.java]

When the package declaration of a `package-info.java` carries an
annotation whose name resolves to `java.lang.Deprecated`, the semantic
stage MUST report the warning J15017 IneffectiveDeprecatedAnnotation at
the package name, at the last `.` of a qualified name, in javac's lint
category `deprecation`, off by default, because javac 25's
`Attr.attribPackage` runs `Check.checkDeprecatedAnnotation` on the
package and reports `compiler.warn.deprecated.annotation.has.no.effect`
there under `-Xlint:deprecation`, as a package can't be deprecated (JLS
9.6.4.6). An annotation named `Deprecated` that resolves to another type
reports nothing, and a package declaration in another file reports
J15008 alone, because javac attributes no annotation there.

## REQ-5724

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-9720]

When a doc comment before a class, interface, enum, record, annotation
interface, method, constructor, field or enum constant carries the
`@deprecated` block tag and the declaration has no `@Deprecated`
annotation, the CST validator MUST report the warning J15016
JMissingDeprecatedAnnotation at the declaration's name, at each variable
a field declaration declares, or at the keyword that introduces a type
declaration, in javac's lint category `dep-ann`, which is on with no
`-Xlint` option only from release 9, because javac 25 reports
`compiler.warn.missing.deprecated.annotation` there and its `Lint` adds
`dep-ann` to its defaults only where the source level is 9 or later (JLS
9.6.4.6; javac 25.0.5 reports the line at `--release 9` and none at
`--release 8` without `-Xlint:dep-ann`).

## REQ-5798

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_catch_foreach_resource.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_inside_deprecated_declaration_negative.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_lambda_param_inside_deprecated_negative.java,
  tests/diagnostics/java/15-annotations/IneffectiveDeprecatedAnnotation_lambda_param_unsuppressed_use.java]

A Java type, method, constructor, field or enum constant that
`@Deprecated` or a doc comment's `@deprecated` tag deprecates MUST
suppress every diagnostic of the `deprecation` lint category across its
entire body and initializer, including inside any class declared within
them such as a deprecated enum constant's body or an anonymous class in
a deprecated method, whereas a deprecated local variable or parameter
suppresses none, so spoon's `@Deprecated` method
`m3(U param, @Deprecated int p2)` reports no J15017, uses of deprecated
declarations inside classes declared in a deprecated member's body or
initializer report no J30002, and a use of a deprecated method in the
initializer of a `@Deprecated` local still reports J30002, because javac
25's `Lint.augment` drops `deprecation` only inside a symbol that
`isDeprecatableViaAnnotation` and applies that suppression across the
declaration's whole body, initializer, and nested classes.

## REQ-6029

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]
- elaborates: [REQ-7200]

The CST validator MUST report J15039 SafeVarargsOnNonVarargs at the
declaration's name when `@SafeVarargs` annotates a method or constructor
with no varargs parameter, or J15043 SafeVarargsOnOverridableMethod when
it annotates a varargs method that is neither `static`, `final`, nor
`private`, because javac 25 reports
`compiler.err.varargs.invalid.trustme.anno` there (JLS 9.6.4.7).

## REQ-6030

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs]
- elaborates: [REQ-7200]

The CST validator MUST report J15044 SafeVarargsOnRecordComponent at the
annotation when `@SafeVarargs` annotates a record component, because
javac 25 reports `compiler.err.varargs.invalid.trustme.anno` there (JLS
9.6.4.7).
