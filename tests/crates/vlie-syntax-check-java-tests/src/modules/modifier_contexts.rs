// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::modules::{parse_root, raw, run_check_all, run_on_root};

const MODIFIER_LIST_CHECK: &str = "ModifierList";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    TopLevel,
    ClassMember,
    EnumMember,
    InterfaceMember,
    AnnotationMember,
    Local,
}

const ALL_CONTEXTS: [Context; 6] = [
    Context::TopLevel,
    Context::ClassMember,
    Context::EnumMember,
    Context::InterfaceMember,
    Context::AnnotationMember,
    Context::Local,
];

const ALL_MODIFIERS: [(SyntaxKind, &str); 12] = [
    (PUBLIC_KW, "public"),
    (PROTECTED_KW, "protected"),
    (PRIVATE_KW, "private"),
    (STATIC_KW, "static"),
    (ABSTRACT_KW, "abstract"),
    (FINAL_KW, "final"),
    (NATIVE_KW, "native"),
    (SYNCHRONIZED_KW, "synchronized"),
    (TRANSIENT_KW, "transient"),
    (VOLATILE_KW, "volatile"),
    (STRICTFP_KW, "strictfp"),
    (DEFAULT_KW, "default"),
];

fn eval_modifier(
    kind: SyntaxKind,
    context: Context,
    modifier: SyntaxKind,
    spelling: &str,
    prepend_annotation: bool,
) -> Vec<DiagnosticKind> {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SOURCE_FILE));
    let owners: &[SyntaxKind] = match context {
        Context::TopLevel => &[],
        Context::ClassMember => &[CLASS_DECL, CLASS_BODY],
        Context::EnumMember => &[ENUM_DECL, ENUM_BODY],
        Context::InterfaceMember => &[INTERFACE_DECL, CLASS_BODY],
        Context::AnnotationMember => &[ANNOTATION_DECL, CLASS_BODY],
        Context::Local => &[BLOCK],
    };
    for &owner in owners {
        builder.start_node(raw(owner));
    }
    builder.start_node(raw(kind));
    builder.start_node(raw(MODIFIER_LIST));
    if prepend_annotation {
        builder.start_node(raw(ANNOTATION));
        builder.token(raw(AT), "@");
        builder.token(raw(IDENT), "A");
        builder.finish_node();
        builder.token(raw(WHITESPACE), " ");
    }
    builder.token(raw(modifier), spelling);
    builder.finish_node();
    builder.finish_node();
    for _ in owners {
        builder.finish_node();
    }
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    run_on_root(
        &root,
        MODIFIER_LIST_CHECK,
        DiagnosticKind::JModifierNotAllowed,
        TargetVersions::default(),
    )
    .into_iter()
    .map(|d| d.kind)
    .collect()
}

fn assert_matrix_row(
    kind: SyntaxKind,
    context: Context,
    allowed: &[SyntaxKind],
    conflicts: &[SyntaxKind],
) {
    let is_local_type = context == Context::Local
        && matches!(
            kind,
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_DECL
        );
    for (modifier, spelling) in ALL_MODIFIERS {
        let expected = if allowed.contains(&modifier) {
            vec![]
        } else if conflicts.contains(&modifier) {
            vec![DiagnosticKind::JConflictingModifiers]
        } else {
            vec![DiagnosticKind::JModifierNotAllowed]
        };

        // Prepending `@A` ensures local `static` is not the first token of a block statement.
        let actual = eval_modifier(kind, context, modifier, spelling, is_local_type);
        assert_eq!(
            actual, expected,
            "{kind:?} in {context:?} with `{spelling}`"
        );

        if is_local_type && modifier == STATIC_KW {
            let leading = eval_modifier(kind, context, STATIC_KW, "static", false);
            assert!(
                leading.is_empty(),
                "leading static on local {kind:?} should defer to parser: {leading:?}"
            );
        }
    }
}

#[test]
fn class_decl_contextual_permission_matrix() {
    assert_matrix_row(
        CLASS_DECL,
        Context::TopLevel,
        &[PUBLIC_KW, ABSTRACT_KW, FINAL_KW, STRICTFP_KW],
        &[],
    );
    for ctx in [Context::ClassMember, Context::EnumMember] {
        assert_matrix_row(
            CLASS_DECL,
            ctx,
            &[
                PUBLIC_KW,
                PROTECTED_KW,
                PRIVATE_KW,
                ABSTRACT_KW,
                STATIC_KW,
                FINAL_KW,
                STRICTFP_KW,
            ],
            &[],
        );
    }
    for ctx in [Context::InterfaceMember, Context::AnnotationMember] {
        assert_matrix_row(
            CLASS_DECL,
            ctx,
            &[PUBLIC_KW, ABSTRACT_KW, STATIC_KW, FINAL_KW, STRICTFP_KW],
            &[PRIVATE_KW, PROTECTED_KW],
        );
    }
    assert_matrix_row(
        CLASS_DECL,
        Context::Local,
        &[ABSTRACT_KW, FINAL_KW, STRICTFP_KW],
        &[],
    );
}

#[test]
fn interface_and_annotation_decl_contextual_permission_matrix() {
    for kind in [INTERFACE_DECL, ANNOTATION_DECL] {
        assert_matrix_row(
            kind,
            Context::TopLevel,
            &[PUBLIC_KW, ABSTRACT_KW, STRICTFP_KW],
            &[FINAL_KW],
        );
        for ctx in [Context::ClassMember, Context::EnumMember] {
            assert_matrix_row(
                kind,
                ctx,
                &[
                    PUBLIC_KW,
                    PROTECTED_KW,
                    PRIVATE_KW,
                    ABSTRACT_KW,
                    STATIC_KW,
                    STRICTFP_KW,
                ],
                &[FINAL_KW],
            );
        }
        for ctx in [Context::InterfaceMember, Context::AnnotationMember] {
            assert_matrix_row(
                kind,
                ctx,
                &[PUBLIC_KW, ABSTRACT_KW, STATIC_KW, STRICTFP_KW],
                &[FINAL_KW, PRIVATE_KW, PROTECTED_KW],
            );
        }
        assert_matrix_row(
            kind,
            Context::Local,
            &[ABSTRACT_KW, STRICTFP_KW],
            &[FINAL_KW],
        );
    }
}

#[test]
fn enum_decl_contextual_permission_matrix() {
    assert_matrix_row(ENUM_DECL, Context::TopLevel, &[PUBLIC_KW, STRICTFP_KW], &[]);
    for ctx in [Context::ClassMember, Context::EnumMember] {
        assert_matrix_row(
            ENUM_DECL,
            ctx,
            &[PUBLIC_KW, PROTECTED_KW, PRIVATE_KW, STATIC_KW, STRICTFP_KW],
            &[],
        );
    }
    for ctx in [Context::InterfaceMember, Context::AnnotationMember] {
        assert_matrix_row(
            ENUM_DECL,
            ctx,
            &[PUBLIC_KW, STATIC_KW, STRICTFP_KW],
            &[PRIVATE_KW, PROTECTED_KW],
        );
    }
    assert_matrix_row(ENUM_DECL, Context::Local, &[STRICTFP_KW], &[]);
}

#[test]
fn record_decl_contextual_permission_matrix() {
    assert_matrix_row(
        RECORD_DECL,
        Context::TopLevel,
        &[PUBLIC_KW, FINAL_KW, STRICTFP_KW],
        &[],
    );
    for ctx in [Context::ClassMember, Context::EnumMember] {
        assert_matrix_row(
            RECORD_DECL,
            ctx,
            &[
                PUBLIC_KW,
                PROTECTED_KW,
                PRIVATE_KW,
                STATIC_KW,
                FINAL_KW,
                STRICTFP_KW,
            ],
            &[],
        );
    }
    for ctx in [Context::InterfaceMember, Context::AnnotationMember] {
        assert_matrix_row(
            RECORD_DECL,
            ctx,
            &[PUBLIC_KW, STATIC_KW, FINAL_KW, STRICTFP_KW],
            &[PRIVATE_KW, PROTECTED_KW],
        );
    }
    assert_matrix_row(RECORD_DECL, Context::Local, &[FINAL_KW, STRICTFP_KW], &[]);
}

#[test]
fn method_decl_contextual_permission_matrix() {
    let class_method = &[
        PUBLIC_KW,
        PROTECTED_KW,
        PRIVATE_KW,
        ABSTRACT_KW,
        STATIC_KW,
        FINAL_KW,
        SYNCHRONIZED_KW,
        NATIVE_KW,
        STRICTFP_KW,
    ];
    for ctx in [
        Context::TopLevel,
        Context::ClassMember,
        Context::EnumMember,
        Context::Local,
    ] {
        assert_matrix_row(METHOD_DECL, ctx, class_method, &[]);
    }
    assert_matrix_row(
        METHOD_DECL,
        Context::InterfaceMember,
        &[
            PUBLIC_KW,
            PRIVATE_KW,
            ABSTRACT_KW,
            STATIC_KW,
            DEFAULT_KW,
            STRICTFP_KW,
        ],
        &[],
    );
    assert_matrix_row(
        METHOD_DECL,
        Context::AnnotationMember,
        &[PUBLIC_KW, ABSTRACT_KW],
        &[],
    );
}

#[test]
fn constructor_and_field_decl_contextual_permission_matrix() {
    assert_matrix_row(CONSTRUCTOR_DECL, Context::EnumMember, &[PRIVATE_KW], &[]);
    for ctx in [
        Context::TopLevel,
        Context::ClassMember,
        Context::InterfaceMember,
        Context::AnnotationMember,
        Context::Local,
    ] {
        assert_matrix_row(
            CONSTRUCTOR_DECL,
            ctx,
            &[PUBLIC_KW, PROTECTED_KW, PRIVATE_KW],
            &[],
        );
    }

    for ctx in [Context::InterfaceMember, Context::AnnotationMember] {
        assert_matrix_row(FIELD_DECL, ctx, &[PUBLIC_KW, STATIC_KW, FINAL_KW], &[]);
    }
    for ctx in [
        Context::TopLevel,
        Context::ClassMember,
        Context::EnumMember,
        Context::Local,
    ] {
        assert_matrix_row(
            FIELD_DECL,
            ctx,
            &[
                PUBLIC_KW,
                PROTECTED_KW,
                PRIVATE_KW,
                STATIC_KW,
                FINAL_KW,
                TRANSIENT_KW,
                VOLATILE_KW,
            ],
            &[],
        );
    }
}

#[test]
fn module_parameter_component_and_pattern_permission_matrix() {
    for ctx in ALL_CONTEXTS {
        assert_matrix_row(MODULE_DECL, ctx, &[], &[]);
        assert_matrix_row(PARAM, ctx, &[FINAL_KW], &[]);
        assert_matrix_row(RECORD_COMPONENT, ctx, &[], &[]);
        assert_matrix_row(TYPE_PATTERN, ctx, &[FINAL_KW], &[]);
        assert_matrix_row(UNNAMED_PATTERN, ctx, &[FINAL_KW], &[]);
        assert_matrix_row(RECORD_PATTERN, ctx, &[], &[]);
    }
}

#[test]
fn unlisted_declaration_kinds_and_detached_modifier_list_allow_all_modifiers() {
    for kind in [
        LOCAL_VAR_DECL,
        CATCH_CLAUSE,
        INITIALIZER_BLOCK,
        ENUM_CONSTANT,
    ] {
        for (modifier, spelling) in ALL_MODIFIERS {
            let actual = eval_modifier(kind, Context::Local, modifier, spelling, false);
            assert!(
                actual.is_empty(),
                "unlisted {kind:?} with `{spelling}`: {actual:?}"
            );
        }
    }

    for (modifier, spelling) in ALL_MODIFIERS {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(MODIFIER_LIST));
        builder.token(raw(modifier), spelling);
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diags = run_on_root(
            &root,
            MODIFIER_LIST_CHECK,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "detached `{spelling}`: {diags:?}");
    }
}

#[test]
fn enum_class_body_parents_resolve_to_enum_member_context() {
    for parent_chain in [
        &[ENUM_DECL, CLASS_BODY][..],
        &[ENUM_BODY, CLASS_BODY][..],
        &[ENUM_DECL, ENUM_BODY][..],
    ] {
        for (modifier, spelling, allowed) in [
            (PRIVATE_KW, "private", true),
            (PUBLIC_KW, "public", false),
            (PROTECTED_KW, "protected", false),
        ] {
            let mut builder = GreenNodeBuilder::new();
            for &owner in parent_chain {
                builder.start_node(raw(owner));
            }
            builder.start_node(raw(CONSTRUCTOR_DECL));
            builder.start_node(raw(MODIFIER_LIST));
            builder.token(raw(modifier), spelling);
            builder.finish_node();
            builder.finish_node();
            for _ in parent_chain {
                builder.finish_node();
            }
            let root = SyntaxNode::new_root(builder.finish());
            let diags = run_on_root(
                &root,
                MODIFIER_LIST_CHECK,
                DiagnosticKind::JModifierNotAllowed,
                TargetVersions::default(),
            );
            let expected = if allowed { 0 } else { 1 };
            assert_eq!(
                diags.len(),
                expected,
                "{parent_chain:?} with `{spelling}`: {diags:?}"
            );
        }
    }
}

#[test]
fn parsed_source_context_classification_matches_permission_table() {
    for valid in [
        "public final class C {}",
        "public strictfp enum E { A; private E() {} protected transient int f; }",
        "public final record R(int x) { public R {} private static int s; }",
        "interface I { public static final int X = 1; private static void h() {} }",
        "@interface A { public static final int X = 1; public abstract int m(); }",
        "class C { void m() { final class L {} final record R() {} strictfp enum E { A } } }",
    ] {
        let diags = run_check_all(
            valid,
            MODIFIER_LIST_CHECK,
            DiagnosticKind::JModifierNotAllowed,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    for (rejected, expected_kind) in [
        ("protected class C {}", DiagnosticKind::JModifierNotAllowed),
        (
            "enum E { A; protected E() {} }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "interface I { protected void m(); }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "interface I { synchronized void m(); }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "@interface A { static int m(); }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "@interface A { private int x = 1; }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "interface I { transient int x = 1; }",
            DiagnosticKind::JModifierNotAllowed,
        ),
        (
            "interface I { private record R() {} }",
            DiagnosticKind::JConflictingModifiers,
        ),
        (
            "@interface A { protected enum E { X } }",
            DiagnosticKind::JConflictingModifiers,
        ),
        (
            "class C { void m() { @A static class L {} } }",
            DiagnosticKind::JModifierNotAllowed,
        ),
    ] {
        let root = parse_root(rejected);
        let diags = run_on_root(
            &root,
            MODIFIER_LIST_CHECK,
            expected_kind,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{rejected}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{rejected}");
    }
}
