// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::{FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::analysis::ParentMap;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_check_java::all_checks;
use vlie_syntax_kind::SyntaxKind::{self, *};

#[derive(Clone, Copy, Debug)]
enum Context {
    TopLevel,
    ClassMember,
    EnumMember,
    InterfaceMember,
    AnnotationMember,
    Local,
}

const CONTEXTS: [Context; 6] = [
    Context::TopLevel,
    Context::ClassMember,
    Context::EnumMember,
    Context::InterfaceMember,
    Context::AnnotationMember,
    Context::Local,
];

fn modifiers(
    kind: SyntaxKind,
    context: Context,
    modifier: SyntaxKind,
    spelling: &str,
) -> Vec<DiagnosticKind> {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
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
    for owner in owners {
        builder.start_node(raw(*owner));
    }
    builder.start_node(raw(kind));
    builder.start_node(raw(MODIFIER_LIST));
    builder.token(raw(modifier), spelling);
    builder.finish_node();
    builder.finish_node();
    for _ in owners {
        builder.finish_node();
    }
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let list = root
        .descendants()
        .find(|node| node.kind() == MODIFIER_LIST)
        .unwrap();
    let check = all_checks()
        .iter()
        .find(|check| check.name() == "ModifierList")
        .unwrap();
    let mut diagnostics = Vec::new();
    check.visit(
        &list,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        &mut diagnostics,
    );
    for diagnostic in &diagnostics {
        assert_eq!(usize::from(diagnostic.range.start()), 0);
        assert_eq!(usize::from(diagnostic.range.end()), spelling.len());
    }
    diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.kind)
        .collect()
}

#[test]
fn modifier_table_has_a_row_for_every_declaration_kind() {
    // Recovered declarations can carry a modifier in any of these contexts.
    // A native modifier is forbidden on every type, parameter and component.
    // Observe the table through its registered check rather than accessing it.
    for kind in [
        CLASS_DECL,
        INTERFACE_DECL,
        ENUM_DECL,
        RECORD_DECL,
        ANNOTATION_DECL,
        PARAM,
        RECORD_COMPONENT,
    ] {
        for context in CONTEXTS {
            assert_eq!(
                modifiers(kind, context, NATIVE_KW, "native"),
                [DiagnosticKind::JModifierNotAllowed],
                "{kind:?} in {context:?}"
            );
        }
    }
    for kind in [METHOD_DECL, CONSTRUCTOR_DECL, FIELD_DECL] {
        for context in [
            Context::ClassMember,
            Context::EnumMember,
            Context::InterfaceMember,
            Context::AnnotationMember,
        ] {
            let (modifier, spelling) = if kind == METHOD_DECL {
                (TRANSIENT_KW, "transient")
            } else {
                (NATIVE_KW, "native")
            };
            assert_eq!(
                modifiers(kind, context, modifier, spelling),
                [DiagnosticKind::JModifierNotAllowed],
                "{kind:?} in {context:?}"
            );
        }
    }
}

#[test]
fn type_and_member_modifier_rows_choose_the_contextual_permissions() {
    for (kind, context, modifier, spelling, expected) in [
        (CLASS_DECL, Context::TopLevel, PUBLIC_KW, "public", vec![]),
        (
            CLASS_DECL,
            Context::TopLevel,
            PRIVATE_KW,
            "private",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            CLASS_DECL,
            Context::ClassMember,
            PRIVATE_KW,
            "private",
            vec![],
        ),
        (
            CLASS_DECL,
            Context::InterfaceMember,
            PRIVATE_KW,
            "private",
            vec![DiagnosticKind::JConflictingModifiers],
        ),
        (
            CLASS_DECL,
            Context::AnnotationMember,
            PROTECTED_KW,
            "protected",
            vec![DiagnosticKind::JConflictingModifiers],
        ),
        (
            CLASS_DECL,
            Context::Local,
            PUBLIC_KW,
            "public",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (CLASS_DECL, Context::Local, FINAL_KW, "final", vec![]),
        (
            INTERFACE_DECL,
            Context::TopLevel,
            FINAL_KW,
            "final",
            vec![DiagnosticKind::JConflictingModifiers],
        ),
        (
            INTERFACE_DECL,
            Context::Local,
            ABSTRACT_KW,
            "abstract",
            vec![],
        ),
        (
            ENUM_DECL,
            Context::TopLevel,
            ABSTRACT_KW,
            "abstract",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            ENUM_DECL,
            Context::EnumMember,
            PRIVATE_KW,
            "private",
            vec![],
        ),
        (RECORD_DECL, Context::Local, FINAL_KW, "final", vec![]),
        (
            RECORD_DECL,
            Context::TopLevel,
            ABSTRACT_KW,
            "abstract",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            METHOD_DECL,
            Context::InterfaceMember,
            PRIVATE_KW,
            "private",
            vec![],
        ),
        (
            METHOD_DECL,
            Context::AnnotationMember,
            PRIVATE_KW,
            "private",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            CONSTRUCTOR_DECL,
            Context::EnumMember,
            PUBLIC_KW,
            "public",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            CONSTRUCTOR_DECL,
            Context::ClassMember,
            PUBLIC_KW,
            "public",
            vec![],
        ),
        (
            FIELD_DECL,
            Context::InterfaceMember,
            VOLATILE_KW,
            "volatile",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            FIELD_DECL,
            Context::ClassMember,
            VOLATILE_KW,
            "volatile",
            vec![],
        ),
        (PARAM, Context::Local, FINAL_KW, "final", vec![]),
        (
            RECORD_COMPONENT,
            Context::Local,
            FINAL_KW,
            "final",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (TYPE_PATTERN, Context::Local, FINAL_KW, "final", vec![]),
        (
            UNNAMED_PATTERN,
            Context::Local,
            PUBLIC_KW,
            "public",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            RECORD_PATTERN,
            Context::Local,
            FINAL_KW,
            "final",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
        (
            MODULE_DECL,
            Context::TopLevel,
            PUBLIC_KW,
            "public",
            vec![DiagnosticKind::JModifierNotAllowed],
        ),
    ] {
        assert_eq!(
            modifiers(kind, context, modifier, spelling),
            expected,
            "{kind:?} in {context:?}"
        );
    }
}
