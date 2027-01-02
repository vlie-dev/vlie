---
artifact: requirements
topic: java-diagnostics-redeclaration-conflicts
revised: 2026-12-31
---

# Java Diagnostics Redeclaration Conflicts requirements

## REQ-4350

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateClass.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateClass_kotlin_class_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateClass_mixed_scope_negative.java,
  crates/analysis/vlie-analysis-declarations-java/src/redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

When two or more distinct source files in the same compilation declare a
top-level type with the same package and simple name, the semantic
analysis MUST report J05001 DuplicateClass at each copy except the first
in the workspace's file order, because javac 25's `Enter.visitClassDef`
reports `compiler.err.duplicate.class` at each copy it enters after the
first in command-line order.

Two copies of `p.C` produce one J05001, reported at the second copy.

## REQ-4351

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/TypeAlreadyDefinedInUnit.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/TypeAlreadyDefinedInUnit_002.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/TypeAlreadyDefinedInUnit_003.java]

When two type declarations in the same enclosing scope share a simple
name, the semantic analysis MUST report J05002 TypeAlreadyDefinedInUnit
on the second and each later declaration.

## REQ-4352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/TypePackageNameClash.java]

When a top-level type's fully-qualified name equals a package in which
some other type is declared, the semantic analysis MUST report J05003
TypePackageNameClash at the type, and at the package declaration of each
file declaring a type in that package, where javac 25 reports
`compiler.err.pkg.clashes.with.class.of.same.name`.

## REQ-4353

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateLabel.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateLabel_class_boundary_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateLabel_direct_and_lambda.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateLabel_negative.java]

When a Java labeled statement reuses the name of a label declared by an
enclosing statement before the nearest class boundary, including through
a lambda, the syntax analysis MUST report J05004 DuplicateLabel. When
two labeled statements with the same label are siblings at the same
block level rather than nested, the syntax analysis MUST NOT report
J05004 DuplicateLabel, as JLS section 14.7 allows.

## REQ-4354

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/pattern_redeclaration.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_case_label_redeclares_group_local.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_catch_parameter_redeclares_pattern_variable.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_completing_exhaustive_switch_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_enhanced_for_body.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_exhaustive_else_switch_introduces_nothing.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_exhaustive_switch_before_unreachable_break.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_local_redeclares_pattern_after_exhaustive_switch.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/PatternVariable_dollar_sign.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined_without_a_platform_library.java]

A local variable, parameter, exception parameter or lambda parameter
declared while a local variable or parameter of its name is in scope
MUST report J05005 VariableAlreadyDefined, because JLS 6.4 makes the
second declaration a compile-time error, and javac 25 rejects it with
`compiler.err.already.defined`.

## REQ-4355

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined_enum_constant.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined_enum_fields.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined_without_a_platform_library.java]

A second field of one name in one class body MUST report J05006
FieldAlreadyDefined, because JLS 8.3 forbids two fields of one name in a
class, and javac 25 rejects the second with
`compiler.err.already.defined`.

## REQ-4356

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_duplicate_constructor.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_enum_implicit_methods.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_enum_resolved_implicit_signatures.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_qualified_member_type_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_receiver_annotations_bounds.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_resolved_equivalent_types.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_enum_fixed_class_identity_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/FieldAlreadyDefined_without_a_platform_library.java]

A method or constructor declared in one body with the same name and
signature as an earlier one MUST report J05007 MethodAlreadyDefined,
whatever its parameter names, explicit receiver, type annotations,
return type, or the order of its type parameter bounds, with an explicit
`java.lang.Object` bound equal to the implicit bound, because JLS 8.4.2
forbids two override-equivalent signatures in one class, and javac 25
rejects the second with `compiler.err.already.defined`.

## REQ-4357

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/TypeParameterAlreadyDefined.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/TypeParameterAlreadyDefined_shadowing_negative.java]

A type parameter listed twice in one class's or method's type parameter
list MUST report J05008 TypeParameterAlreadyDefined, because JLS 8.1.2
and 8.4.4 forbid two type parameters of one name in a list, and javac 25
rejects the second with `compiler.err.already.defined`.

## REQ-4358

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/PublicTypeInWrongFile.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/PublicTypeInWrongFile_matching_name_negative.java,
  tests/diagnostics/java/27-version-gates/SealedClassBelowMinVersion_sealed_modifier.java]

A public top-level type declared in a file not named after it MUST
report J05009 PublicTypeInWrongFile, because JLS 7.6 lets a file-based
compiler require the match, and javac 25 rejects it with
`compiler.err.class.public.should.be.in.file`.

## REQ-4359

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/BadSourceFileName.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/BadSourceFileName_identifier_name_negative.java]

A compact source file whose name before `.java` is no Java identifier
MUST report J05010 BadSourceFileName, because the file's name names its
implicitly declared class (JLS 7.3), and javac 25 rejects it with
`compiler.err.bad.file.name`.

## REQ-4360

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/pattern_redeclaration.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/PatternVariable_dollar_sign.java]

When a pattern variable is declared where a pattern variable of its name
is in scope through the operands of one condition, a branch or loop body
that isn't a block, or a case label's guard, rule body or group
statements outside any block, when a pattern declares two pattern
variables of one name, or when two operands of one `&&`, `||` or `?:`
introduce a pattern variable of one name on the outcomes JLS 6.3.1
pairs, the semantic analysis MUST report J05011 DuplicatePatternVariable
at the later variable, or at the operator for the paired outcomes,
because JLS 6.3.1 and 14.30.1 make each a compile-time error, and javac
25 reports `compiler.err.match.binding.exists` for it.

## REQ-5399

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/ArrayAndVarargs_type_annotation.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/MethodAlreadyDefined_resolved_equivalent_types.java]

When a class declares two methods or constructors of one name whose
signatures differ only in that one declares an array parameter where the
other declares a variable arity parameter of the same type, the semantic
analysis MUST report J05012 ArrayAndVarargs at the later declaration's
name, and not J05007, because JLS 8.4.2 gives the two one signature and
javac 25 reports `compiler.err.array.and.varargs` for it.

## REQ-5400

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/redeclaration_members.rs]

When two top-level or member types of one file have different simple
names but one binary name, such as a member `Foo$Bar` beside a member
`Bar` of a member `Foo`, the semantic analysis MUST report J05013
SameBinaryName at the later type's name, because JLS 13.1 gives each
type its binary name and javac 25 reports
`compiler.err.same.binary.name` for the second.

## REQ-5480

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_interleaved_accessors.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_distinct_components_negative.java]

When a Java record header names a component like an earlier component of
the same header, the semantic analysis MUST report J05014
DuplicateRecordComponent at the later component's name, because a
record's components declare one field and one accessor each (Java
Language Specification 8.10.1) and javac 25 reports
`compiler.err.already.defined` with `kindname.record.component` there.

## REQ-5542

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_accessor_once_per_name.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_interleaved_accessors.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicateRecordComponent_annotated_first_component.java]

When a record header names two or more components alike, the semantic
analysis MUST report a second J05014 DuplicateRecordComponent once for
that name, over the type of its first component, unless the record
declares a method of that name with no parameter or the name is that of
an argument-less `java.lang.Object` method, because javac 25's
`TypeEnter.addAccessor` adds an accessor for each component with no
declared one, skipping those names, and `MemberEnter`'s uniqueness check
reports every repeated accessor as `already.defined` with
`kindname.method` at that one position.

## REQ-5548

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicatePackageInfo.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicatePackageInfo_other_packages_negative.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicatePackageInfo_qualified_package.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/DuplicatePackageInfo_mixed_scope_negative.java,
  tests/crates/vlie-analysis-declarations-java-tests/tests/it/java_redeclaration.rs,
  crates/analysis/vlie-analysis-declarations-java/src/redeclaration.rs]

When a `package-info.java` declares a package that another
`package-info.java` of the same compilation and the same module
declares, and that other file comes first in the compilation's file
order, the semantic analysis MUST report the warning J05015
DuplicatePackageInfo at the package name, always on. javac 25's
`Enter.visitTopLevel` warns `compiler.warn.pkg-info.already.seen` there
for the second such file it enters, in its command line's order, because
the package keeps the first file's annotations and comment.

## REQ-6833

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/declaration_checks.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/synthetic_names.rs,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_class_file_superclass.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_local_and_anonymous.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_nested_body_classes.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_nested_capture.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_constants.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_ctor_ref.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_early_construction.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_erasure.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_hidden_member.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_new_anonymous.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_new_local.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_new_member.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_package_member.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_private_member.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_pruned.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_qualified_super.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/SyntheticNameConflict_review_super_ctor.java]

An inner class whose enclosing-instance field javac keeps MUST fire
J05016 SyntheticNameConflict at the class when a field of a superclass
has the field's name, `this$N` as `Lower.outerThisName` builds it, and a
type erasing to the enclosing class; the field is kept below release 18,
and from release 18 when a body of the class or a nested class traverses
the field of the enclosing-instance chain or the class is serializable.
An implicit receiver supplied to a creation, constructor reference or
superclass call, or to a qualified `this` or `super` or a non-static
member access, retains every field traversed to reach its accessible
instance. A constructor uses its own parameter for its first link.
Classes declared during early construction skip the inaccessible
instance under construction. A simple constant-variable read and a
constant conditional branch pruned by Lower retain no fields. A field
javac drops fires nothing, because javac 25's
`Lower.shouldEmitOuterThis` drops an unread field from release 18 on and
`Lower.checkConflicts` reports `compiler.err.cannot.generate.class` with
`compiler.misc.synthetic.name.conflict` only for a field it generates.

## REQ-6865

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: REQ-4354
- tests:
  [tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_case_label_redeclares_group_local.java,
  tests/diagnostics/java/05-redeclaration-and-conflicts/VariableAlreadyDefined_catch_parameter_redeclares_pattern_variable.java]

A try-with-resources resource MUST be in scope for J05005
VariableAlreadyDefined in the rest of its resource list and in the try
block only, so a variable of its name declared in the try block, or a
later resource of its name, fires, and an exception parameter or a local
of its name in a catch clause, the finally block or after the statement
doesn't, because JLS 14.20.3 gives a resource that scope and javac 25's
`Attr.visitTry` attributes the resources and the try block in a scope it
leaves before the catch clauses and the finally block.
