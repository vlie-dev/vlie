---
artifact: requirements
topic: java-diagnostics-resolution
revised: 2026-12-31
---

# Java Diagnostics Resolution requirements

## REQ-4400

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/06-resolution/UnresolvedQualifierSegment_002.java,
  tests/diagnostics/java/06-resolution/UnresolvedQualifierSegment_chain_through_inaccessible_field.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java]

When a qualifier segment of a dotted use-site name in a file without
syntax errors is neither a type, an in-scope type parameter, nor an
existing package, the inference MUST report J06001
UnresolvedQualifierSegment on the first such segment. A simple value
receiver of a method invocation falls under REQ-4403.

## REQ-4401

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/diagnostics/java/06-resolution/UndefinedLabel.java,
  tests/diagnostics/java/06-resolution/UndefinedLabel_class_initializer.java]

When a labeled `break` or `continue` names a label that no enclosing
labeled statement declares before the nearest method, constructor,
lambda, or class body boundary, the syntax analysis MUST report J06002
UndefinedLabel.

## REQ-4402

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/resolution.rs,
  tests/diagnostics/java/06-resolution/AmbiguousReference.java,
  tests/diagnostics/java/06-resolution/AmbiguousReference_003.java,
  tests/diagnostics/java/06-resolution/AmbiguousReference_unequal_depth.java,
  tests/diagnostics/java/06-resolution/AmbiguousReference_qualified_member_type.java,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs]

When a simple value name resolves to members inherited from two
unrelated supertypes with distinct owners, the inference MUST report
J06003 AmbiguousReference even when the fields occur at different
inheritance depths. A qualified type name MUST report the same
diagnostic at any segment with multiple unhidden inherited member types
(JLS 8.3, 8.5).

## REQ-4403

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/AnnotationValueMustBeNameValue_comparison_among_several.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_pattern_after_exhaustive_switch_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_pattern_after_non_exhaustive_switch.java,
  tests/diagnostics/java/11-call-application/InvalidArgumentCount_unresolved_receiver.java,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs]

When a single-segment value name in a file without syntax errors
resolves to nothing in the scope chain, the enclosing type's supertype
chain is fully resolved, and the name is not a type, a type parameter, a
type declared in the file, or an enum constant, the inference MUST
report J06004 UnresolvedName. This includes the simple receiver in
`missing.g(1, 2)` when `missing` names no type or package.

## REQ-4404

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java,
  tests/diagnostics/java/06-resolution/EnumSuperMethod.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_module_name.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_module_name_positive.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_overloads_positive.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_setter.java,
  tests/diagnostics/java/11-call-application/NoApplicableOverload_collect_after_unavailable_lambda_method.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_kotlin_internal_unknown_module.java]

When a method call whose receiver type is not `Error` finds no matching
method in member lookup or in scope resolution in any overload phase,
the inference MUST report J06005 UnresolvedMethod.

## REQ-4405

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/06-resolution/UnresolvedField.java,
  tests/diagnostics/java/06-resolution/UnresolvedField_002.java,
  tests/diagnostics/java/08-type-compatibility/ArrayRequired_array_switch_index_negative.java]

When a field access on a source or class file class type whose supertype
chain is fully resolved finds no field of that name in the type or its
supertypes, the inference MUST report J06006 UnresolvedField.

## REQ-4406

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/resolution.rs,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java]

When a named type in a cast, `new`, or `instanceof` position resolves to
no source or classpath type, is not an in-scope type parameter, and
matches no type declared in the file, the inference MUST report J06007
UnresolvedTypeRef.

## REQ-4407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

When a method call's receiver type is `Error`, the inference MUST NOT
report J06005 UnresolvedMethod for that call or bind it to a same-named
method of the enclosing class.

## REQ-5481

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/diagnostics/java/06-resolution/IllegalReferenceToRestrictedType.java]

When a Java source compiled for release 10 or later writes `var` with
type arguments as a type, as in `var<String> list()`, the semantic
analysis MUST report J06008 IllegalReferenceToRestrictedType at the
type, and the syntax analysis MUST report no J01087 there, because from
release 10 `var` names no type (Java Language Specification 3.9, 14.4)
and javac 25 reports `compiler.err.illegal.ref.to.restricted.type` as it
attributes the declaration.

## REQ-5497

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/lambda_params.rs,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_explicit_then_implicit.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_local_type_names.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_implicit_then_explicit.java]

When a lambda's parameter list mixes typed and untyped parameters and an
untyped parameter's name resolves to no type, the analysis MUST report
J06007 UnresolvedTypeRef at the name and J06004 UnresolvedName at each
use of the name in the body, beside J01066, because javac 25 reads the
name as a type with no parameter name.

## REQ-5499

- class: functional
- status: approved
- revised: 2026-11-30
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java]

When an annotation's simple type name resolves to no type, the analysis
MUST report J06007 UnresolvedTypeRef at the name, because javac 25
reports `compiler.err.cant.resolve.location` with `kindname.class`
there.

## REQ-5521

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java]

When a `uses` directive or a `provides` directive of a module
declaration, complete or lacking its `with`, names a type by a qualified
name that resolves to no type, and its qualifier is neither a type nor a
package that declares a type of its own in source or on the classpath,
nor a package whose last segment is `java`, the module analysis MUST
report J06001 UnresolvedQualifierSegment for the qualifier at the `.`
before the name's last segment. javac 25 attributes each directive's
names (`Modules.UsesProvidesVisitor.visitUses` and `visitProvides` call
`Attr.attribType`, the service of a `provides` without its `with`
included) and reports `compiler.err.doesnt.exist` for a package no type
of which it has read, except one named `java`
(`Resolve.SymbolNotFoundError.getDiagnostic`); a package counts as read
once `ClassFinder.includeClassFile` includes a type of it or of a
subpackage, and attributing a directive reads no subpackage first, so
`javax` and `jdk` don't exist there.

## REQ-5523

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java]

When a `uses` directive or a `provides` directive of a module
declaration names a type that resolves to no type through the module
declaration's imports, its own sources or the classpath, by a simple
name, by a qualified name whose qualifier is a type, or by a qualified
name whose qualifier is a package that declares a type of its own or
whose last segment is `java`, the module analysis MUST report J06007
UnresolvedTypeRef at the name's last segment, recording the `.` before
it as where javac reports a qualified name. javac 25 attributes each
directive's names (`Modules.UsesProvidesVisitor.visitUses` and
`visitProvides` call `Attr.attribType`) and reports
`compiler.err.cant.resolve` for the simple name and
`compiler.err.cant.resolve.location` for the qualified one
(`Resolve.SymbolNotFoundError.getDiagnostic`).

## REQ-5544

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java]

When a class type in a declaration's signature (including a local or
anonymous class signature checked by the type inference model) is a
qualified name `a.b.C` that resolves to no type, no prefix of whose
qualifier names a type in scope, and whose qualifier names a package
that declares no type of its own and is not named `java`, Vlie MUST
report `J06001 UnresolvedQualifierSegment` over the qualifier, recording
the `.` before the last name as the compiler position.

## REQ-5546

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_missing_member_type_of_field.java]

When a class type in a declaration's signature is a qualified name
`a.b.C` that resolves to no type, no prefix of whose qualifier names a
type in scope, and whose qualifier names a package that declares a type
of its own or is named `java`, the semantic analysis MUST report J06007
UnresolvedTypeRef at `C`, recording the `.` before it as javac's
position. javac 25's `Resolve.SymbolNotFoundError.getDiagnostic` reports
`compiler.err.cant.resolve.location` with the package as the location
there.

When a prefix of such a name's qualifier names a type that has no member
type of the next name, the analyzer MUST report J06007 UnresolvedTypeRef
at that name, reported at the `.` before it, as javac reports
`cant.resolve.location` there.

## REQ-5547

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_scopes.rs,
  tests/diagnostics/java/01-syntax/AnnotationValueMustBeNameValue_comparison_among_several.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_local_field_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_local_method_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_local_shadow_negative.java]

When a simple name, or the first segment of a two-segment name, in an
element value of an annotation outside a body names no variable and no
type in the annotation's scope, the semantic analysis MUST report J06004
UnresolvedName at that name, because javac 25's `Annotate` attributes
each element value in the environment of the annotated declaration and
`Resolve` reports `cant.resolve` with `kindname.variable` there. The
scope of an annotation on a class is the scope around the class, and
that of one on a member its class's, with the enclosing classes' fields,
own and inherited, the static imports, the package and `java.lang`, and
a method's parameters for the annotations on the method and its
parameters. For a member of a local class, the class's fields take
precedence over locals and parameters in the surrounding body. REQ-6820
covers annotations on statements and REQ-6821 covers longer names that
can start with a package.

## REQ-5549

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_constants.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_scopes.rs,
  tests/diagnostics/java/06-resolution/UnresolvedField.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_callable_and_local_fields.java,
  tests/diagnostics/java/06-resolution/UnresolvedField_002.java]

When a qualified name in an element value of an annotation outside a
body has a qualifier that names a type, source or class file, and a last
segment that names no field and no nested type of it, own or inherited,
the semantic analysis MUST report J06006 UnresolvedField at the last
segment, recorded at the `.` before it, because javac 25's
`Attr.visitSelect` reports `cant.resolve.location` with
`kindname.variable` at the selection's position while `Annotate`
attributes the value.

## REQ-5624

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/source_path_diagnostics.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java,
  tests/diagnostics/java/06-resolution/SourceFileWithoutClass_mixed_scope.java]

When a type name in a compiled Java file resolves to no type, and javac
would look the name up as `p.C` and find the file `p/C.java` under an
entry of the file's source path that declares no top-level type `p.C`,
the analysis MUST report J06010 SourceFileWithoutClass at the reference,
in place of J06001 or J06007, and only at the first such reference to
`p.C` in the compilation: the first in the file, in the first file of
the compilation that has one and is eligible for full semantic analysis
under REQ-8742. javac 25's `JavaCompiler.complete` reads the source path
file, finds no class `p.C` after entering it and throws
`ClassFinder.BadClassFile` with `compiler.misc.bad.source.file.header`
and `compiler.misc.file.doesnt.contain.class`, which
`Check.completionError` reports once as `compiler.err.cant.access`; the
failed class is reused for every later reference.

## REQ-5715

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

Name resolution MUST NOT resolve a Java simple name in an expression to
a method of an anonymous or local class, so a field or a captured local
of the same name outside that class is found and no J06005
UnresolvedMethod or J08001 TypeMismatch follows from typing the name as
the method's result, because JLS 6.5.6.1 reads a simple expression name
as a variable and javac 25's `Resolve.findIdent` looks it up among
variables only.

## REQ-6813

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

When an array type stands where a value belongs, as in `Nope[] + 1`, and
its unqualified element type names no type in scope, the analysis MUST
report J06007 UnresolvedTypeRef at the element's name beside J01089 and
J08006, because javac 25's parser reads the brackets as an array type
(`JavacParser.bracketsSuffix`) and attribution resolves its element as a
type, reporting `compiler.err.cant.resolve.location` with
`kindname.class`.

## REQ-6820

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_constants.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_scopes.rs,
  tests/diagnostics/java/01-syntax/AnnotationValueMustBeNameValue_comparison_among_several.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_in_body.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_in_body_negative.java,
  tests/diagnostics/java/15-annotations/NonConstantAnnotationValue_callable_and_local_fields.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_local_method_negative.java]

A name in an element value of an annotation on a local variable or a
local class MUST resolve in the scope of the statement the annotation
modifies, the body's locals and parameters before the enclosing classes'
members and the imports, firing J06004 UnresolvedName where it names
nothing there, or J06006 UnresolvedField for a missing member of a type,
because javac 25's `Attr` attributes a local variable's and a local
class's annotations in the environment of the declaring statement and
`Resolve` reports `compiler.err.cant.resolve.location` for a name it
doesn't find there.

## REQ-6821

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotations_uses.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java]

A name of three or more segments in an annotation's element value, no
prefix of which names a variable or a type, MUST be read as a type named
by its second-to-last segment in the package its earlier segments name:
when that package declares no type and isn't named `java` it fires
J06001 UnresolvedQualifierSegment for the package, and otherwise J06007
UnresolvedTypeRef for the type, each recorded at the `.` before the
type's name, because javac 25's `Attr.visitSelect` attributes the
qualifier with a package allowed and reports `compiler.err.doesnt.exist`
for a package it has read no type of, or
`compiler.err.cant.resolve.location` with `kindname.class`, at that
selection.

## REQ-6835

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/deprecation_elements_and_profiles.rs,
  tests/diagnostics/java/06-resolution/ClassFileUnreadable.java,
  tests/diagnostics/java/06-resolution/ClassFileUnreadable_constant_out_of_range.java,
  tests/diagnostics/java/06-resolution/ClassFileUnreadable_invalid_utf8_from_release_22.java]

When Java source names a class whose class file has a `final` field with
a `ConstantValue` attribute that javac rejects, a constant on a field of
a class type other than `String`, a constant of another kind than the
field's type, or an `int` constant out of the range of a `boolean`,
`byte`, `char` or `short` field, the analysis MUST report J06009
ClassFileUnreadable at the name that uses the class.

javac 25's `ClassReader` throws `BadClassFile` with the fragments
`bad.constant.value.type`, `bad.constant.value` and `bad.constant.range`
from its `ConstantValue` attribute reader, and reports
`compiler.err.cant.access` with `compiler.misc.bad.class.file.header`
where it completes the class.

## REQ-6842

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

When a simple name in a Java body names no field the innermost class
declares, and a supertype of that class declares a field of the name the
body can't access, the resolution MUST take the name from an accessible
field of the name declared on a supertype path that passes through no
type declaring a field of the name before it, such as an interface
beside the superclass, and from the enclosing class when no such path
exists, so it never reads a field of the name that the hiding
supertype's own supertypes declare through that supertype, because a
field hides every field of its name in its class's supertypes whatever
its access (JLS 8.3), so the subclass inherits neither along that path,
and javac 25's `Resolve.findField` returns an access error at the hiding
field, recurses into the superclass and each interface, and keeps a
field found on another path over that access error (`Resolve.bestOf`),
and `Resolve.findVar` passes over an access error for the enclosing
scope's field. jetty-util's `ResourceFactoryInternals.LifeCycle` reads
`ResourceFactory.LOG` through `ResourceFactory.LifeCycle` although its
superclass `AbstractLifeCycle` declares a private `LOG`.

## REQ-6843

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_folding.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_invalidation.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_names.rs,
  tests/crates/vlie-analysis-annotations-java-tests/tests/it/annotation_values_scopes.rs,
  tests/diagnostics/java/01-syntax/AnnotationValueMustBeNameValue_comparison_among_several.java]

The names in the element values of an annotation whose own type resolves
to no type MUST be resolved and reported as those of any other
annotation, J06004 UnresolvedName for a name nothing in scope declares,
whenever the annotation stands where javac attributes one, on a
declaration, a type parameter or a type use and not inside a tree error
recovery wrapped, because javac 25's
`Annotate.attributeAnnotationValues` attributes every value of an
annotation whose type is unresolved against an erroneous element type,
and `Resolve` reports `compiler.err.cant.resolve.location` with
`kindname.variable` for `ElementType` in `@Target(ElementType.TYPE_USE)`
when neither `Target` nor `ElementType` is imported.

## REQ-6861

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/11-call-application/InaccessibleMember_hidden_constructor_applicability.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_003.java]

When a Java method invocation has no accessible applicable candidate
among the methods its receiver's class declares or inherits, overload
resolution MUST report an inaccessible applicable candidate as J04001
only when it is the one candidate javac's diagnostic form compares,
report it among the inapplicable candidates as J11002 when it stands
beside another inaccessible applicable candidate or an inapplicable one,
and report no access error when no candidate applies, because javac 25's
`Resolve.selectBest` folds each access error into the inapplicable
candidates of `cant.apply.symbols` (JDK-8255968) and checks access only
of an applicable method, and its compact form leaves out each candidate
of another arity, so a lone inaccessible candidate of the call's arity
keeps `cant.apply.symbol` with `report.access`.

## REQ-6864

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

When a Java expression is a primitive type followed by one or more `[]`
and `::`, the parser MUST read the qualifier as an array type, so
`double[][]::new` is the array constructor reference `int -> double[][]`
and `source.stream().map(s -> new double[0]).toArray(double[][]::new)`
reports no J08001, because JLS 15.13 makes an array type the qualifier
of an array constructor reference and javac 25's `JavacParser.term3`
reads a primitive type there as a type.

## REQ-6866

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/resolution.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/raw_types.rs,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java]

A qualified Java type name written in a body MUST resolve its first
segment as a simple type name in the body's scope, so a member type an
anonymous or local class inherits from its supertype heads it, and
`new Cancelable.ForFuture(f)` in an anonymous class implementing an
interface that declares `Cancelable` reports no J06007, while
`new Cancelable.Missing()` there still does, because javac 25 resolves a
qualified type name's qualifier as a type name in scope
(`Attr.visitSelect` on the qualifier, `Resolve.findType`, which searches
the members, inherited ones included, of each enclosing class, the
anonymous class first; JLS 6.5.5.2, 8.5).

## REQ-6870

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java]

A simple type name in a Java body MUST resolve to a type variable of a
generic method of an anonymous or local class whose body declares a
class around it, and of a local or anonymous class around it, reporting
no J06007, so `(T) new Bar()` in a `new Converter<>() {... }` inside an
anonymous class's `<T extends Bar> getConverter`, and `(This) this` in a
field of a local `class B<This extends B<This>>`, are casts to those
type variables, because each of those type parameters is in scope
throughout the declaration it belongs to (JLS 6.3), and javac 25's
`Resolve.findType` walks every enclosing scope, the method scopes of
enclosing inner methods among them, before the imports.

## REQ-6876

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

The function type of a Java functional interface parameterized with an
unbounded wildcard MUST take that type parameter's declared bound for
it, or `Object` where the bound names a type parameter, so a lambda for
`(Listener<?>)`, with `Listener<M extends CharSequence>`, takes its
`message` parameter as a `CharSequence` and `message.length()` reports
no J06005, because JLS 9.9 derives the function type from the
non-wildcard parameterization, which replaces `?` with the parameter's
bound, as javac 25's `Types.removeWildcards` does for a lambda's target
(`Attr.visitLambda`).

## REQ-6880

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-4306]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleMember.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_003.java]

When a simple name that names no variable, type or package in scope is
the whole qualifier of a Java field access or method call,
`LOG.debug()`, and a field of the name exists that the code can't
access, the type inference MUST report J04001 InaccessibleMember at the
name in place of J06001, while a name heading a longer qualifier,
`LOG.value.length()`, stays J06001, because javac 25's
`Attr.visitSelect` attributes the qualifier of a value or method
selection as a variable or a type, never a package, so
`Resolve.findIdentInternal` keeps the `AccessError` that
`Resolve.findVar` returns and reports `compiler.err.report.access`,
while the qualifier of a selection that is itself a qualifier may be a
package, so `findIdentInternal` returns a package and javac reports
`compiler.err.doesnt.exist`.

## REQ-6898

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java]

Java method resolution MUST take a protected method declared in another
package as accessible only where a class enclosing the call is a
subclass of its class, so junit's
`.extracting(TestDescriptor::getUniqueId, TestMethodOverridingTests::getSourceMethod)`
on an AssertJ collection assert selects the public
`extracting(Function...)` and reports no J06005 on the `containsExactly`
that follows, because JLS 6.6.2 limits protected access from another
package to subclasses, and JLS 15.12.2.1 makes only accessible methods
candidates.

## REQ-6900

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/06-resolution/AmbiguousReference_type_in_class_literal.java,
  tests/diagnostics/java/06-resolution/UnresolvedMethod_receiver_with_a_missing_supertype.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_annotation_value_of_unresolved_annotation.java]

When a class type in the signature of a Java local or anonymous class
names no type in the scopes around the class (including return,
parameter, field, or `throws` types, record components, type parameter
bounds, type arguments, `extends`/`implements` clauses, or anonymous
class creation), the type inference model MUST report
`J06007 UnresolvedTypeRef` at the unresolved name (recording the
preceding `.` for member types), while remaining silent for enclosing
type variables, declared or inherited member types, earlier local
classes in the same block, and imported types.
