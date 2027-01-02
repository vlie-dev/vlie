// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused branch and boundary cases for the registered syntax checks.

use super::{ExpectedDiagnostic, assert_ranges, check_kotlin, check_kotlin_with_version};
use vlie_core::{KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind as D;

#[test]
fn return_scope_tracks_nested_declarations() {
    for source in [
        "class C { init { return } }",
        "fun f() { class C { init { return } } }",
        "val x = object { init { return } }",
    ] {
        assert_ranges(source, D::KReturnOutsideFunction, &["return"]);
    }
    for source in [
        "fun f() { return }",
        "class C { constructor() { return } }",
        "val x: Int get() { return 1 }",
        "fun f() { while (true) { break; continue } }",
        "val x = run { return@run }",
    ] {
        assert_ranges(source, D::KReturnOutsideFunction, &[]);
    }
}

#[test]
fn ordinary_statement_contexts_discard_when_values() {
    for (source, expected) in [
        ("val x = when {}", &["when {}"][..]),
        ("fun f() { while (when {}) {} }", &["when {}"]),
        ("fun f() { do {} while (when {}) }", &["when {}"]),
        ("fun f() { while (true) when {} }", &[]),
        ("fun f() { do when {} while (true) }", &[]),
        ("fun f() { a@ when {} }", &[]),
        ("fun f() = if (true) { when {} } else 1", &["when {}"]),
        ("fun f() = if (true) { when {}; 1 } else 2", &[]),
        ("fun f() = when (x) { else -> when {} }", &["when {}"]),
        ("fun f() = try { when {} } catch (e: E) { 0 }", &["when {}"]),
        ("fun f() = try { 1 } catch (e: E) { when {} }", &["when {}"]),
        ("fun f() = try { 1 } finally { when {} }", &[]),
    ] {
        assert_ranges(source, D::KEmptyWhenExpression, expected);
    }
}

#[test]
fn subjectless_when_needs_an_unguarded_else_only_in_value_position() {
    for (source, expected) in [
        ("fun f() = when { c -> 1 }", &["when"][..]),
        ("fun f() = when { c -> 1; else -> 2 }", &[]),
        ("fun f() { when { c -> 1 } }", &[]),
        ("fun f() = when (c) { true -> 1 }", &[]),
        ("fun f() = when {}", &[]),
        ("fun f() = if (c) when { d -> 1 } else 2", &["when"]),
    ] {
        assert_ranges(source, D::KNoElseInWhen, expected);
    }
}

#[test]
fn parameter_checks_report_each_offending_token() {
    assert_ranges(
        "fun <reified T, reified U> f() {}",
        D::KReifiedWithoutInline,
        &["reified", "reified"],
    );
    assert_ranges(
        "inline fun <reified T> f() {}",
        D::KReifiedWithoutInline,
        &[],
    );
    assert_ranges(
        "fun f() { class Local<reified T> }",
        D::KReifiedWithoutInline,
        &[],
    );
    assert_ranges(
        "fun f(val x: Int, var y: Int) {}",
        D::KValOrVarOnParameter,
        &["val", "var"],
    );
    assert_ranges(
        "fun f(noinline x: () -> Unit, crossinline y: () -> Unit) {}",
        D::KInlineParameterModifierWithoutInline,
        &["noinline", "crossinline"],
    );
    assert_ranges(
        "class C(vararg x: Int, y: Int, vararg z: Int, vararg w: Int)",
        D::KMultipleVarargParameters,
        &["vararg z: Int", "vararg w: Int"],
    );
    assert_ranges(
        "fun f() { val <T> x = 1 }",
        D::KLocalVariableWithTypeParameters,
        &["<T>"],
    );
    assert_ranges(
        "val <T> T.x: Int get() = 1",
        D::KLocalVariableWithTypeParameters,
        &[],
    );
}

#[test]
fn property_decisions_distinguish_initializers_accessors_and_delegates() {
    let cases: &[(D, &str, usize)] = &[
        (
            D::KAbstractPropertyWithInitializer,
            "abstract class C { abstract val x: Int = 1 }",
            1,
        ),
        (
            D::KAbstractPropertyWithInitializer,
            "abstract class C { abstract val x: Int get() = 1 }",
            1,
        ),
        (
            D::KAbstractPropertyWithInitializer,
            "abstract class C { abstract var x: Int\n set(v) {} }",
            1,
        ),
        (
            D::KAbstractPropertyWithInitializer,
            "abstract class C { abstract val x: Int }",
            0,
        ),
        (
            D::KAbstractPropertyWithInitializer,
            "abstract class C { abstract val x by foo }",
            0,
        ),
        (
            D::KInitializerRequiredForDestructuringDeclaration,
            "fun f() { val (x, y) }",
            1,
        ),
        (
            D::KInitializerRequiredForDestructuringDeclaration,
            "fun f() { val (x, y) = pair }",
            0,
        ),
        (
            D::KVariableWithNoTypeNoInitializer,
            "val x by lazy { 1 }",
            0,
        ),
        (D::KVariableWithNoTypeNoInitializer, "val x", 1),
        (
            D::KPropertyInitializerError,
            "interface I { abstract val x: Int = 1 }",
            0,
        ),
        (
            D::KPropertyInitializerError,
            "interface I { fun f() { val x = 1 } }",
            0,
        ),
        (D::KConstInWrongScope, "class C { const val x = 1 }", 1),
        (
            D::KConstInWrongScope,
            "class C { companion object { const val x = 1 } }",
            0,
        ),
        (
            D::KConstInWrongScope,
            "val x = object { const val y = 1 }",
            1,
        ),
    ];
    for &(code, source, count) in cases {
        assert_eq!(check_kotlin(source, code).len(), count, "{source}");
    }
}

#[test]
fn modifier_reports_conflicts_at_most_once_per_token() {
    let cases: &[(&str, &[ExpectedDiagnostic])] = &[
        (
            "public private protected class C",
            &[
                (D::KConflictingModifiers, 0, 6),
                (D::KConflictingModifiers, 7, 14),
                (D::KConflictingModifiers, 15, 24),
            ],
        ),
        (
            "open open open class C",
            &[
                (D::KDuplicateModifier, 5, 9),
                (D::KDuplicateModifier, 10, 14),
            ],
        ),
        ("private open class C", &[]),
        (
            "class C { private open fun f() {} }",
            &[
                (D::KConflictingModifiers, 10, 17),
                (D::KConflictingModifiers, 18, 22),
            ],
        ),
        (
            "class C(private x: Int)",
            &[(D::KModifierNotApplicable, 8, 15)],
        ),
        ("class C(private val x: Int)", &[]),
        ("lateinit fun f() {}", &[(D::KModifierNotApplicable, 0, 8)]),
    ];
    for &(source, expected) in cases {
        let actual: Vec<_> = check_kotlin(source, "KModifierList")
            .into_iter()
            .map(|diagnostic| {
                (
                    diagnostic.kind,
                    usize::from(diagnostic.range.start()),
                    usize::from(diagnostic.range.end()),
                )
            })
            .collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn literal_boundaries_are_independent_of_radix() {
    for text in [
        "9223372036854775807",
        "0x7fff_ffff_ffff_ffff",
        "18446744073709551615u",
        "0xffff_ffff_ffff_ffffuL",
        "1.0",
        "1e1000",
    ] {
        let source = format!("val x = {text}");
        assert_ranges(&source, D::KIntegerOverflow, &[]);
    }
    for text in [
        "9223372036854775808",
        "0x8000_0000_0000_0000",
        "18446744073709551616uL",
        "0x1_0000_0000_0000_0000uL",
    ] {
        let source = format!("val x = {text}");
        assert_ranges(&source, D::KIntegerOverflow, &[text]);
    }
}

#[test]
fn feature_gates_only_own_syntax_that_requires_the_feature() {
    let versions = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..Default::default()
    };
    for (source, code, count) in [
        (
            "class C { typealias X = Int }",
            D::KLocalTypeAliasNotEnabled,
            0,
        ),
        (
            "class C { fun f() { typealias X = Int } }",
            D::KLocalTypeAliasNotEnabled,
            1,
        ),
        ("val x = [1, [2, 3]]", D::KCollectionLiteralNotEnabled, 1),
        ("@A([1, 2]) class C", D::KCollectionLiteralNotEnabled, 0),
        (
            "import unrelated.contracts.*\nfun f() contract [returns()] {}",
            D::KContractSyntaxNotEnabled,
            0,
        ),
    ] {
        assert_eq!(
            check_kotlin_with_version(source, code, versions).len(),
            count,
            "{source}"
        );
    }
}

#[test]
fn data_class_parameter_recovery_keeps_valid_neighbors() {
    assert_ranges(
        "data class C(val x: Int, y: Int, vararg val z: Int)",
        D::KDataClassInvalidParameter,
        &["y", "z"],
    );
    assert_ranges(
        "data class C(val x: Int, var y: Int,)",
        D::KDataClassInvalidParameter,
        &[],
    );
    assert_ranges(
        "class C(x: Int, vararg z: Int)",
        D::KDataClassInvalidParameter,
        &[],
    );
}

#[test]
fn sam_interface_rejects_abstract_properties_but_allows_concrete_accessors() {
    assert_ranges(
        "fun interface I { fun invoke(); val x: Int; val y: Int get() = 1 }",
        D::KFunInterfaceAbstractProperty,
        &["x"],
    );
    assert_ranges(
        "interface I { val x: Int }",
        D::KFunInterfaceAbstractProperty,
        &[],
    );
    assert_ranges(
        "fun interface I { fun invoke(); val x: Int get() { return 1 } }",
        D::KFunInterfaceAbstractProperty,
        &[],
    );
}

#[test]
fn sam_abstract_methods_cannot_be_generic_or_have_defaults() {
    assert_ranges(
        "fun interface I { fun <T> convert(x: T): String }",
        D::KFunInterfaceAbstractMethodWithTypeParameters,
        &["convert"],
    );
    assert_ranges(
        "fun interface I { fun convert(x: Int): String; fun <T> id(x: T) = x }",
        D::KFunInterfaceAbstractMethodWithTypeParameters,
        &[],
    );
    assert_ranges(
        "fun interface I { fun convert(x: Int = 1, y: Int, z: Int = 2): String }",
        D::KFunInterfaceAbstractMethodWithDefaultValue,
        &["x", "z"],
    );
    assert_ranges(
        "fun interface I { fun convert(x: Int): String; fun helper(y: Int = 2) = y }",
        D::KFunInterfaceAbstractMethodWithDefaultValue,
        &[],
    );
}

#[test]
fn value_class_properties_must_have_no_storage() {
    let source =
        "value class C(val x: Int) { val y = 1; val z by lazy { 1 }; val w: Int get() = x }";
    assert_ranges(source, D::KValueClassBackingField, &["y"]);
    assert_ranges(source, D::KValueClassDelegatedProperty, &["z"]);
    assert_ranges(
        "class C(val x: Int) { val y = 1; val z by lazy { 1 } }",
        D::KValueClassBackingField,
        &[],
    );
}

#[test]
fn assignment_and_increment_targets_use_distinct_shapes() {
    for (source, count) in [
        ("fun f() { ++1 }", 1),
        ("fun f() { g()++ }", 1),
        ("fun f() { x++ }", 0),
        ("fun f() { ++a.x }", 0),
        ("fun f() { a[i]++ }", 0),
        ("fun f() { !true }", 0),
        ("fun f() { -1 }", 0),
    ] {
        assert_eq!(
            check_kotlin(source, D::KVariableExpected).len(),
            count,
            "{source}"
        );
    }
}

#[test]
fn registry_has_unique_diagnostic_owners_and_exact_language_scope() {
    use vlie_core::Language;
    let checks = vlie_syntax_check_kotlin::all_checks();
    let mut names = Vec::new();
    let mut codes = Vec::new();
    for check in checks {
        assert!(!names.contains(&check.name()), "{}", check.name());
        names.push(check.name());
        assert_eq!(
            check.languages(),
            &[Language::Kotlin, Language::KotlinScript]
        );
        assert!(!check.interested_kinds().is_empty(), "{}", check.name());
        assert!(!check.codes().is_empty(), "{}", check.name());
        for code in check.codes() {
            assert!(!codes.contains(code), "{code:?}");
            codes.push(*code);
        }
    }
    assert!(std::ptr::eq(checks, vlie_syntax_check_kotlin::all_checks()));
}

#[test]
fn jumps_in_loop_headers_and_bodies_resolve_distinct_targets() {
    for (source, code, expected) in [
        ("fun f() { break }", D::KBreakOutsideLoop, &["break"][..]),
        (
            "fun f() { continue }",
            D::KContinueOutsideLoop,
            &["continue"],
        ),
        (
            "fun f() { while (break) {} }",
            D::KBreakOutsideLoop,
            &["break"],
        ),
        (
            "fun f() { for (x in continue) {} }",
            D::KContinueOutsideLoop,
            &["continue"],
        ),
        ("fun f() { do {} while (break) }", D::KBreakOutsideLoop, &[]),
        (
            "fun f() { while (true) { break } }",
            D::KBreakOutsideLoop,
            &[],
        ),
        (
            "fun f() { while (true) { fun g() { break } } }",
            D::KNonLocalBreakInNonInlineLambda,
            &["break"],
        ),
        (
            "fun f() { while (true) { fun g() { continue } } }",
            D::KNonLocalContinueInNonInlineLambda,
            &["continue"],
        ),
        (
            "fun f() { while (true) { run { break } } }",
            D::KNonLocalBreakInNonInlineLambda,
            &[],
        ),
    ] {
        assert_ranges(source, code, expected);
    }
}

#[test]
fn supertype_initializer_requires_a_primary_constructor() {
    assert_ranges(
        "class C : B(1) { constructor() : super(1) {} }",
        D::KSupertypeInitializedWithoutPrimaryConstructor,
        &["B(1)"],
    );
    assert_ranges(
        "class C : B(1)",
        D::KSupertypeInitializedWithoutPrimaryConstructor,
        &[],
    );
    assert_ranges(
        "class C() : B(1) { constructor(x: Int) : this() {} }",
        D::KSupertypeInitializedWithoutPrimaryConstructor,
        &[],
    );
    assert_ranges(
        "class C : B { constructor() : super() {} }",
        D::KSupertypeInitializedWithoutPrimaryConstructor,
        &[],
    );
}

#[test]
fn modifier_compatibility_is_symmetric_and_checks_every_conflict_group() {
    // The declaration positions keep contextual modifiers in the parser's
    // modifier list. Each decision is observed through its owning check.
    let incompatible = [
        ("in", "out", "class C<", " T>"),
        ("private", "protected", "", " class C"),
        ("private", "public", "", " class C"),
        ("private", "internal", "", " class C"),
        ("protected", "public", "", " class C"),
        ("protected", "internal", "", " class C"),
        ("public", "internal", "", " class C"),
        ("final", "open", "", " class C"),
        ("final", "abstract", "", " class C"),
        ("open", "sealed", "", " class C"),
        ("final", "sealed", "", " class C"),
        ("data", "open", "", " class C"),
        ("data", "inner", "", " class C"),
        ("data", "abstract", "", " class C"),
        ("data", "sealed", "", " class C"),
        ("data", "inline", "", " class C"),
        ("data", "value", "", " class C"),
        ("data", "expect", "", " class C"),
        ("const", "override", "", " val x = 1"),
        ("const", "abstract", "", " val x: Int"),
        ("const", "open", "", " val x = 1"),
        ("private", "override", "", " fun f() {}"),
        ("crossinline", "noinline", "fun f(", " p: () -> Unit) {}"),
        ("sealed", "inner", "", " class C"),
        ("expect", "actual", "", " class C"),
    ];
    let compatible = [
        ("abstract", "open", "", " class C"),
        ("abstract", "sealed", "", " class C"),
        ("data", "final", "", " class C"),
        ("public", "override", "", " fun f() {}"),
        ("inline", "suspend", "", " fun f() {}"),
        ("const", "final", "", " val x = 1"),
        ("private", "open", "", " class C"),
        ("private", "abstract", "", " class C"),
        ("protected", "open", "", " class C"),
        ("internal", "final", "", " class C"),
        ("data", "public", "", " class C"),
        ("sealed", "public", "", " class C"),
        ("const", "private", "", " val x = 1"),
        ("inline", "public", "", " fun f() {}"),
        ("expect", "public", "", " class C"),
    ];
    let declarations = [(&incompatible[..], true), (&compatible[..], false)];
    let diagnostics = |source: &str, target| {
        check_kotlin_with_version(source, "KModifierList", target)
            .into_iter()
            .map(|diagnostic| {
                (
                    diagnostic.kind,
                    usize::from(diagnostic.range.start()),
                    usize::from(diagnostic.range.end()),
                )
            })
            .collect::<Vec<_>>()
    };
    for kotlin in [KotlinVersion::V2_4, KotlinVersion::V2_5] {
        let target = TargetVersions {
            kotlin,
            ..Default::default()
        };
        let mut repeated_declarations = std::collections::BTreeSet::new();
        for (pairs, conflicting) in declarations {
            for &(left, right, prefix, suffix) in pairs {
                for (first, second) in [(left, right), (right, left)] {
                    let source = format!("{prefix}{first} {second}{suffix}");
                    let second_start = prefix.len() + first.len() + 1;
                    let expected: &[ExpectedDiagnostic] = if conflicting {
                        &[
                            (
                                D::KConflictingModifiers,
                                prefix.len(),
                                prefix.len() + first.len(),
                            ),
                            (
                                D::KConflictingModifiers,
                                second_start,
                                second_start + second.len(),
                            ),
                        ]
                    } else {
                        &[]
                    };
                    assert_eq!(
                        diagnostics(&source, target),
                        expected,
                        "{source}, {kotlin:?}"
                    );
                    repeated_declarations.insert((prefix, first, suffix));
                }
            }
        }
        for (prefix, modifier, suffix) in repeated_declarations {
            let single = format!("{prefix}{modifier}{suffix}");
            assert!(
                diagnostics(&single, target).is_empty(),
                "{single}, {kotlin:?}"
            );
            let doubled = format!("{prefix}{modifier} {modifier}{suffix}");
            let second_start = prefix.len() + modifier.len() + 1;
            assert_eq!(
                diagnostics(&doubled, target),
                [(
                    D::KDuplicateModifier,
                    second_start,
                    second_start + modifier.len()
                )],
                "{doubled}, {kotlin:?}"
            );
        }
        for (left, right) in [("private", "open"), ("private", "abstract")] {
            for (first, second) in [(left, right), (right, left)] {
                let source = format!("{first} {second} fun f()");
                assert_eq!(
                    diagnostics(&source, target),
                    [
                        (D::KConflictingModifiers, 0, first.len()),
                        (
                            D::KConflictingModifiers,
                            first.len() + 1,
                            first.len() + 1 + second.len()
                        ),
                    ],
                    "{source}, {kotlin:?}"
                );
            }
        }
    }
}

#[test]
fn direct_feature_visits_use_the_default_target() {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language};
    use vlie_syntax::analysis::ParentMap;
    use vlie_syntax::parser::{AstNode, ParseMode};

    let source = "context(x: Int) fun f() { val [a, b] = [1, 2]; when (a) { 1 if x > 0 -> 2 } }\nclass C { typealias X = Int }";
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);
    let checks = vlie_syntax_check_kotlin::all_checks();
    for (name, expected) in [
        ("KWhenGuardVersionCheck", &[][..]),
        ("KContextReceiverVersionCheck", &[]),
        ("KNestedTypeAliasVersionCheck", &[]),
        ("KNameBasedDestructuringVersionCheck", &[]),
        ("KFeatureGateCheck", &[D::KCollectionLiteralNotEnabled]),
    ] {
        let own = checks.iter().find(|c| c.name() == name).unwrap();
        let mut diagnostics = Vec::new();
        for node in root
            .descendants()
            .filter(|n| own.interested_kinds().contains(&n.kind()))
        {
            own.visit(
                &node,
                &parents,
                FileId::new(0),
                Language::Kotlin,
                &mut diagnostics,
            );
        }
        let kinds: Vec<_> = diagnostics.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, expected, "{name}");
        let contextual = check_kotlin(source, name);
        let actual: Vec<_> = diagnostics.iter().map(|d| (d.kind, d.range)).collect();
        let expected: Vec<_> = contextual.iter().map(|d| (d.kind, d.range)).collect();
        assert_eq!(actual, expected, "{name}: {source}");
    }
}

#[test]
fn enum_constructor_arity_accepts_defaults_and_defers_varargs() {
    assert_ranges(
        "enum class E(val x: Int, val y: Int = 0) { A, B(1), C(1, 2), D(1, 2, 3) }",
        D::KEnumEntryConstructorArityMismatch,
        &["A", "D"],
    );
    assert_ranges(
        "enum class E(vararg val x: Int) { A, B(1), C(1, 2) }",
        D::KEnumEntryConstructorArityMismatch,
        &[],
    );
    assert_ranges(
        "enum class E { A, B(1), C(1, 2); constructor(vararg x: Int) }",
        D::KEnumEntryConstructorArityMismatch,
        &[],
    );
    assert_ranges(
        "enum class E(val x: Int) { A(*args), B({ 1 }), C }",
        D::KEnumEntryConstructorArityMismatch,
        &["C"],
    );
}

#[test]
fn constructor_visibility_rules_apply_to_secondary_constructors() {
    assert_ranges(
        "enum class E { A; public constructor(); internal constructor(x: Int); private constructor(x: String) }",
        D::KNonPrivateConstructorInEnum,
        &["public", "internal"],
    );
    assert_ranges(
        "sealed class C { public constructor(); internal constructor(x: Int); protected constructor(x: String) }",
        D::KNonPrivateOrProtectedConstructorInSealed,
        &["public", "internal"],
    );
    assert_ranges(
        "class C { public constructor(); internal constructor(x: Int) }",
        D::KNonPrivateOrProtectedConstructorInSealed,
        &[],
    );
}

#[test]
fn star_projection_modifier_errors_are_independent_of_conflicts() {
    let source = "fun f(x: List<in out *>) {}";
    assert_ranges(source, D::KModifierNotApplicable, &["in", "out"]);
    assert_ranges(source, D::KConflictingModifiers, &["in", "out"]);
    assert_ranges(
        "fun f(x: List<in in *>) {}",
        D::KModifierNotApplicable,
        &["in", "in"],
    );
    assert_ranges("fun f(x: List<*>) {}", D::KModifierNotApplicable, &[]);
    assert_ranges("fun f(x: List<out Int>) {}", D::KModifierNotApplicable, &[]);
}

#[test]
fn super_receiver_is_valid_only_for_a_member_operation() {
    for expression in [
        "super.foo()",
        "(super).foo()",
        "super + 1",
        "super[0]",
        "1 in super",
        "-super",
    ] {
        let source = format!("class C : Base() {{ fun f() = {expression} }}");
        assert_ranges(&source, D::KSuperIsNotAnExpression, &[]);
    }
    for expression in ["super", "(super)", "1 + super", "super in x", "super == x"] {
        let source = format!("class C : Base() {{ fun f() = {expression} }}");
        assert_ranges(&source, D::KSuperIsNotAnExpression, &["super"]);
    }
}

#[test]
fn direct_checks_ignore_nodes_outside_their_dispatch_kinds() {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, SyntaxContext};
    use vlie_syntax::parser::{AstNode, ParseMode};

    let source = "val value = 1";
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);
    let context = SyntaxContext::new(TargetVersions::default());
    for check in vlie_syntax_check_kotlin::all_checks() {
        if check.interested_kinds().contains(&root.kind()) {
            continue;
        }
        let mut diagnostics = Vec::new();
        check.visit_with_context(
            &root,
            &parents,
            &context,
            FileId::new(0),
            Language::Kotlin,
            &mut diagnostics,
        );
        assert!(
            diagnostics.is_empty(),
            "{}: {source}: {diagnostics:?}",
            check.name()
        );
        check.visit(
            &root,
            &parents,
            FileId::new(0),
            Language::Kotlin,
            &mut diagnostics,
        );
        assert!(
            diagnostics.is_empty(),
            "{}: {source}: {diagnostics:?}",
            check.name()
        );
    }
}

#[test]
fn a_detached_constructor_has_no_object_or_interface_owner() {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language};
    use vlie_syntax::analysis::ParentMap;
    use vlie_syntax::parser::{AstNode, ParseMode};
    use vlie_syntax_kind::SyntaxKind;

    let source = "interface I { constructor() {} }";
    let tree = parse_kotlin(source, ParseMode::Full);
    let constructor = tree
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        .expect("a recovered secondary constructor");
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KConstructorInObjectOrInterface")
        .expect("constructor check");
    let mut diagnostics = Vec::new();
    check.visit(
        &constructor,
        &ParentMap::build(tree.tree().syntax()),
        FileId::new(0),
        Language::Kotlin,
        &mut diagnostics,
    );
    assert_eq!(diagnostics.len(), 1, "{source}");
    let detached = constructor.clone_subtree();
    diagnostics.clear();
    check.visit(
        &detached,
        &ParentMap::build(&detached),
        FileId::new(0),
        Language::Kotlin,
        &mut diagnostics,
    );
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
}
