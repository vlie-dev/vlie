// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recovered class declarations and owner-specific diagnostic boundaries.

use vlie_diagnostics::DiagnosticKind;

#[test]
fn data_class_stray_commas_report_exact_token() {
    for (source, expected) in [
        ("data class D(, val x: Int)", &[","][..]),
        ("data class D(val x: Int,, val y: Int)", &[","][..]),
        ("data class D(val x: Int, val y: Int,)", &[]),
        ("data class D { val x = 1 }", &[]),
        ("class D(, val x: Int)", &[]),
    ] {
        super::assert_ranges(source, DiagnosticKind::KDataClassInvalidParameter, expected);
    }
}

#[test]
fn generated_data_members_exclude_extension_and_generic_overloads() {
    for (source, expected) in [
        (
            "data class D(val x: Int) { fun component1() = x }",
            &["component1"][..],
        ),
        (
            "data class D(val x: Int) { fun String.component1() = x }",
            &[],
        ),
        ("data class D(val x: Int) { fun <T> component1() = x }", &[]),
        (
            "data class D(val x: Int) { fun copy(vararg x: Int) = this }",
            &[],
        ),
        ("data class D { fun component1() = 0 }", &[]),
        ("data class D() { fun component1() = 0 }", &[]),
    ] {
        super::assert_ranges(
            source,
            DiagnosticKind::KDataClassOwnMemberConflict,
            expected,
        );
    }
}

#[test]
fn class_specific_checks_ignore_sibling_declaration_kinds() {
    use DiagnosticKind as D;
    for (source, code, expected) in [
        ("object O", D::KCompanionObjectInInvalidContext, &[][..]),
        (
            "interface I { fun <T> f() }",
            D::KFunInterfaceAbstractMethodWithTypeParameters,
            &[],
        ),
        (
            "fun interface I { fun <T> f() }",
            D::KFunInterfaceAbstractMethodWithTypeParameters,
            &["f"],
        ),
        (
            "interface I { fun f(x: Int = 0) }",
            D::KFunInterfaceAbstractMethodWithDefaultValue,
            &[],
        ),
        ("open class C", D::KValueClassNotFinal, &[]),
        (
            "open value class C(val x: Int)",
            D::KValueClassNotFinal,
            &["open"],
        ),
        ("class Outer { inner class C }", D::KInnerValueClass, &[]),
        (
            "class Outer { inner value class C(val x: Int) }",
            D::KInnerValueClass,
            &["inner"],
        ),
        ("class C { val y = 1 }", D::KValueClassBackingField, &[]),
        ("class C", D::KEnumEntryConstructorArityMismatch, &[]),
        (
            "interface I : J()",
            D::KSupertypeInitializedWithoutPrimaryConstructor,
            &[],
        ),
    ] {
        super::assert_ranges(source, code, expected);
    }
}

#[test]
fn recovered_class_members_do_not_invent_declarations_or_supertypes() {
    use DiagnosticKind as D;
    for (source, code, expected) in [
        ("annotation class A", D::KAnnotationClassSupertype, &[][..]),
        (
            "annotation class A : B",
            D::KAnnotationClassSupertype,
            &[": B"][..],
        ),
        (
            "value class V(val x: Int)",
            D::KValueClassBackingField,
            &[][..],
        ),
        (
            "value class V(val x: Int) { val y = 1 }",
            D::KValueClassBackingField,
            &["y"][..],
        ),
        (
            "enum class E",
            D::KEnumEntryConstructorArityMismatch,
            &[][..],
        ),
        (
            "class C { constructor() {} }",
            D::KSupertypeInitializedWithoutPrimaryConstructor,
            &[][..],
        ),
        (
            "class C : B() { constructor() {} }",
            D::KSupertypeInitializedWithoutPrimaryConstructor,
            &["B()"][..],
        ),
        (
            "data class D(val x: Int) { fun () = 0 }",
            D::KDataClassOwnMemberConflict,
            &[][..],
        ),
        (
            "data class D(val x: Int) { fun copy(x: Int) = this }",
            D::KDataClassOwnMemberConflict,
            &["copy"][..],
        ),
        (
            "fun f() { annotation class }",
            D::KLocalAnnotationClass,
            &[][..],
        ),
        ("fun f() { value class }", D::KLocalValueClass, &[][..]),
        (
            "enum class { A(1) }",
            D::KEnumEntryConstructorArityMismatch,
            &[][..],
        ),
    ] {
        super::assert_ranges(source, code, expected);
    }
}

#[test]
fn data_copy_recovery_does_not_match_unknown_parameter_types() {
    for (source, expected) in [
        ("data class D(val x) { fun copy(x: Int) = this }", &[][..]),
        ("data class D(val x: Int) { fun copy(x) = this }", &[][..]),
        (
            "data class D(val x: Int) { fun copy(x: Int) = this }",
            &["copy"][..],
        ),
    ] {
        super::assert_ranges(
            source,
            DiagnosticKind::KDataClassOwnMemberConflict,
            expected,
        );
    }
}

#[test]
fn a_partial_supertype_list_without_a_specifier_is_ignored() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    // The parser always completes a delegation specifier after the colon,
    // even for invalid input. A partial public CST can lack that child.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_CLASS_DECL as u16));
    builder.start_node(RawKind(K::KT_MODIFIER_LIST as u16));
    builder.token(RawKind(K::IDENT as u16), "annotation");
    builder.finish_node();
    builder.token(RawKind(K::KT_CLASS_KW as u16), "class");
    builder.start_node(RawKind(K::KT_SUPER_TYPE_LIST as u16));
    builder.token(RawKind(K::COLON as u16), ":");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KAnnotationClassSupertype")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    super::assert_ranges(
        "annotation class A : B",
        DiagnosticKind::KAnnotationClassSupertype,
        &[": B"],
    );
}

#[test]
fn invalid_data_parameter_without_a_name_uses_its_own_range() {
    let source = "data class D(: Int)";
    super::assert_ranges(
        source,
        DiagnosticKind::KDataClassInvalidParameter,
        &[": Int"],
    );
}

#[test]
fn partial_enum_entry_without_name_does_not_invent_an_arity_error() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_CLASS_DECL as u16));
    builder.start_node(RawKind(K::KT_MODIFIER_LIST as u16));
    builder.token(RawKind(K::IDENT as u16), "enum");
    builder.finish_node();
    builder.start_node(RawKind(K::KT_NAME as u16));
    builder.token(RawKind(K::IDENT as u16), "E");
    builder.finish_node();
    builder.start_node(RawKind(K::KT_CLASS_BODY as u16));
    builder.start_node(RawKind(K::KT_ENUM_ENTRY as u16));
    builder.token(RawKind(K::L_PAREN as u16), "(");
    builder.token(RawKind(K::INT_LITERAL as u16), "1");
    builder.token(RawKind(K::R_PAREN as u16), ")");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KEnumEntryConstructorArityMismatch")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    super::assert_ranges(
        "enum class E { A(1) }",
        DiagnosticKind::KEnumEntryConstructorArityMismatch,
        &["A"],
    );
}

#[test]
fn a_constructor_under_a_nonclass_recovery_owner_has_no_class_error() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::ERROR as u16));
    builder.start_node(RawKind(K::KT_PRIMARY_CONSTRUCTOR as u16));
    builder.token(RawKind(K::IDENT as u16), "constructor");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KConstructorInObjectOrInterface")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    super::assert_ranges(
        "interface I { constructor() {} }",
        DiagnosticKind::KConstructorInObjectOrInterface,
        &["constructor"],
    );
}

#[test]
fn data_member_without_a_name_does_not_conflict_with_generated_members() {
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::{AstNode, ParseMode, SyntaxNode};
    use vlie_syntax_kind::SyntaxKind as K;

    let source = "data class D(val x: Int) { fun component1() = x }";
    let parse = vlie_ast_kotlin::parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let function = root
        .descendants()
        .find(|node| node.kind() == K::KT_FUN_DECL)
        .unwrap();
    let children: Vec<_> = function
        .children_with_tokens()
        .filter(|element| element.kind() != K::KT_NAME)
        .map(|element| match element {
            rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
            rowan::NodeOrToken::Token(token) => rowan::NodeOrToken::Token(token.green().to_owned()),
        })
        .collect();
    let root = SyntaxNode::new_root(
        function.replace_with(rowan::GreenNode::new(function.green().kind(), children)),
    );
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KDataClassOwnMemberConflict")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    super::assert_ranges(
        source,
        DiagnosticKind::KDataClassOwnMemberConflict,
        &["component1"],
    );
}

#[test]
fn value_and_inline_classes_must_be_final() {
    for kind in ["value", "inline"] {
        for (modifier, expected) in [
            ("", &[][..]),
            ("final ", &[][..]),
            ("open ", &["open"][..]),
            ("abstract ", &["abstract"][..]),
        ] {
            let source = format!("{modifier}{kind} class V(val x: Int)");
            super::assert_ranges(&source, DiagnosticKind::KValueClassNotFinal, expected);
        }
    }
}

#[test]
fn object_and_companion_and_init_contexts_cover_nested_boundaries() {
    use DiagnosticKind as D;
    for (source, code, expected) in [
        // Companion object inside object, anonymous object, or function is invalid.
        (
            "object Outer { companion object Inner {} }",
            D::KCompanionObjectInInvalidContext,
            &["companion object Inner {}"][..],
        ),
        (
            "val o = object { companion object Inner {} }",
            D::KCompanionObjectInInvalidContext,
            &["companion object Inner {}"],
        ),
        (
            "fun f() { companion object Local {} }",
            D::KCompanionObjectInInvalidContext,
            &["companion object Local {}"],
        ),
        // Three companion objects report the second and third.
        (
            "class C { companion object A {}; companion object B {}; companion object C {} }",
            D::KMultipleCompanionObjects,
            &["companion object B {}", "companion object C {}"],
        ),
        // Nested class with its own companion does not collide with outer class companion.
        (
            "class Outer { companion object {}; class Inner { companion object {} } }",
            D::KMultipleCompanionObjects,
            &[],
        ),
        // Init blocks in object, enum, companion, and nested class inside interface are valid.
        ("object O { init {} }", D::KInitBlockInInvalidContext, &[]),
        (
            "class C { companion object { init {} } }",
            D::KInitBlockInInvalidContext,
            &[],
        ),
        (
            "enum class E { A; init {} }",
            D::KInitBlockInInvalidContext,
            &[],
        ),
        (
            "interface I { class Nested { init {} }; companion object { init {} } }",
            D::KInitBlockInInvalidContext,
            &[],
        ),
        // Secondary constructor in companion object and anonymous object literal.
        (
            "class C { companion object { constructor() } }",
            D::KConstructorInObjectOrInterface,
            &["constructor"],
        ),
        (
            "val x = object { constructor() }",
            D::KConstructorInObjectOrInterface,
            &["constructor"],
        ),
        // Primary constructor on interface with explicit `constructor` keyword vs bare parens.
        (
            "interface I constructor(val x: Int)",
            D::KConstructorInObjectOrInterface,
            &["constructor"],
        ),
        (
            "interface I(val x: Int)",
            D::KConstructorInObjectOrInterface,
            &["(val x: Int)"],
        ),
        // Multiple supertype initializers without primary constructor: only initialized ones fire.
        (
            "class C : Base(1), Iface, Other(2) { constructor() : super(1) }",
            D::KSupertypeInitializedWithoutPrimaryConstructor,
            &["Base(1)", "Other(2)"],
        ),
        // Sealed class primary and secondary constructor visibility boundaries.
        (
            "sealed class S internal constructor(val x: Int) {\n\
                public constructor() : this(0)\n\
                protected constructor(s: String) : this(s.length)\n\
                private constructor(b: Boolean) : this(1)\n\
             }",
            D::KNonPrivateOrProtectedConstructorInSealed,
            &["internal", "public"],
        ),
        // Object type parameters ignore object literals and normal objects.
        (
            "object O<T> { val x = 1 }",
            D::KTypeParametersInObject,
            &["<T>"],
        ),
        (
            "val x = object { fun <T> f(t: T) = t }",
            D::KTypeParametersInObject,
            &[],
        ),
    ] {
        super::assert_ranges(source, code, expected);
    }
}

#[test]
fn class_object_checks_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;
    super::assert_script_ranges(
        "companion object Top {}",
        D::KCompanionObjectInInvalidContext,
        &["companion object Top {}"],
    );
    super::assert_script_ranges(
        "class C { companion object A {}; companion object B {} }",
        D::KMultipleCompanionObjects,
        &["companion object B {}"],
    );
    super::assert_script_ranges(
        "interface I { init {} }",
        D::KInitBlockInInvalidContext,
        &["init {}"],
    );
    super::assert_script_ranges(
        "object O { constructor() }",
        D::KConstructorInObjectOrInterface,
        &["constructor"],
    );
    super::assert_script_ranges("object O<T>", D::KTypeParametersInObject, &["<T>"]);
    super::assert_script_ranges(
        "class C : B(1) { constructor() : super(1) }",
        D::KSupertypeInitializedWithoutPrimaryConstructor,
        &["B(1)"],
    );
    super::assert_script_ranges(
        "sealed class S public constructor()",
        D::KNonPrivateOrProtectedConstructorInSealed,
        &["public"],
    );
}
