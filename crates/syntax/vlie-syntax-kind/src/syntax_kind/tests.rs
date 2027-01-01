// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::mem;

#[test]
fn syntax_kind_is_u16() {
    assert_eq!(mem::size_of::<SyntaxKind>(), 2);
}

#[test]
fn from_raw_maps_every_variant_and_rejects_gaps() {
    let mut variants = 0;
    for raw in 0..=u16::MAX {
        if let Some(kind) = SyntaxKind::from_raw(raw) {
            assert_eq!(kind as u16, raw, "raw: {raw:#06x}");
            variants += 1;
        }
    }
    assert_eq!(variants, 475);
    assert_eq!(SyntaxKind::from_raw(0x0008), Some(SyntaxKind::ERROR));
    assert_eq!(SyntaxKind::from_raw(0x0009), None);
    assert_eq!(SyntaxKind::from_raw(u16::MAX), None);
}

#[test]
fn names_round_trip_for_every_assigned_discriminant() {
    for kind in (0..=u16::MAX).filter_map(SyntaxKind::from_raw) {
        assert_eq!(kind.name(), format!("{kind:?}"));
        assert_eq!(SyntaxKind::from_name(kind.name()), Some(kind));
    }
    for name in ["", "ident", "IDENT ", "UNKNOWN_KIND"] {
        assert_eq!(SyntaxKind::from_name(name), None, "{name:?}");
    }
}

#[test]
fn trivia_classification() {
    assert!(SyntaxKind::WHITESPACE.is_trivia());
    assert!(SyntaxKind::NEWLINE.is_trivia());
    assert!(SyntaxKind::LINE_COMMENT.is_trivia());
    assert!(SyntaxKind::BLOCK_COMMENT.is_trivia());
    assert!(SyntaxKind::DOC_COMMENT.is_trivia());
    assert!(!SyntaxKind::IDENT.is_trivia());
    assert!(!SyntaxKind::ERROR.is_trivia());
}

#[test]
fn keyword_classification() {
    assert!(SyntaxKind::ABSTRACT_KW.is_keyword());
    assert!(SyntaxKind::WHILE_KW.is_keyword());
    assert!(SyntaxKind::KT_FUN_KW.is_keyword());
    assert!(SyntaxKind::SC_DEF_KW.is_keyword());
    assert!(SyntaxKind::GR_DEF_KW.is_keyword());
    assert!(!SyntaxKind::IDENT.is_keyword());
    assert!(!SyntaxKind::PLUS.is_keyword());
}

#[test]
fn operator_classification() {
    assert!(SyntaxKind::PLUS.is_operator());
    assert!(SyntaxKind::SPACESHIP.is_operator());
    assert!(SyntaxKind::GT_COLON.is_operator());
    assert!(!SyntaxKind::IDENT.is_operator());
    assert!(!SyntaxKind::ABSTRACT_KW.is_operator());
}

#[test]
fn literal_classification() {
    assert!(SyntaxKind::INT_LITERAL.is_literal());
    assert!(SyntaxKind::UINT_LITERAL.is_literal());
    assert!(SyntaxKind::ULONG_LITERAL.is_literal());
    assert!(SyntaxKind::STRING_LITERAL.is_literal());
    assert!(SyntaxKind::REGEX_LITERAL.is_literal());
    assert!(SyntaxKind::KEYWORD_LIT.is_literal());
    assert!(!SyntaxKind::IDENT.is_literal());
}

#[test]
fn discriminant_values() {
    assert_eq!(SyntaxKind::WHITESPACE as u16, 0x0000);
    assert_eq!(SyntaxKind::INT_LITERAL as u16, 0x0100);
    assert_eq!(SyntaxKind::IDENT as u16, 0x0200);
    assert_eq!(SyntaxKind::PLUS as u16, 0x0300);
    assert_eq!(SyntaxKind::ABSTRACT_KW as u16, 0x0400);
    assert_eq!(SyntaxKind::KT_AS_KW as u16, 0x0500);
    assert_eq!(SyntaxKind::SC_ABSTRACT_KW as u16, 0x0600);
    assert_eq!(SyntaxKind::GR_AS_KW as u16, 0x0700);
    assert_eq!(SyntaxKind::SOURCE_FILE as u16, 0x1000);
    assert_eq!(SyntaxKind::CLASS_DECL as u16, 0x1010);
    assert_eq!(SyntaxKind::BLOCK as u16, 0x1020);
    assert_eq!(SyntaxKind::BINARY_EXPR as u16, 0x1040);
    assert_eq!(SyntaxKind::PRIMITIVE_TYPE as u16, 0x1060);
    assert_eq!(SyntaxKind::TYPE_PATTERN as u16, 0x1070);
    assert_eq!(SyntaxKind::NAME as u16, 0x1080);
}

#[test]
fn java_node_classification() {
    assert!(SyntaxKind::SOURCE_FILE.is_java_node());
    assert!(SyntaxKind::CLASS_DECL.is_java_node());
    assert!(SyntaxKind::BINARY_EXPR.is_java_node());
    assert!(SyntaxKind::SUPER_CLASS.is_java_node());
    assert!(!SyntaxKind::IDENT.is_java_node());
    assert!(!SyntaxKind::PLUS.is_java_node());
    assert!(!SyntaxKind::ABSTRACT_KW.is_java_node());
}

#[test]
fn node_predicates_cover_full_reserved_blocks() {
    use super::kind_impl::{JAVA_NODE_RANGE, KOTLIN_NODE_RANGE};
    assert_eq!(JAVA_NODE_RANGE, 0x1000..=0x1FFF);
    assert_eq!(KOTLIN_NODE_RANGE, 0x2000..=0x2FFF);
    // The top of each block is classified by its own language only.
    assert!(JAVA_NODE_RANGE.contains(&0x1FFF) && !KOTLIN_NODE_RANGE.contains(&0x1FFF));
    assert!(KOTLIN_NODE_RANGE.contains(&0x2FFF) && !JAVA_NODE_RANGE.contains(&0x2FFF));
    // Every defined kind in a block is classified by its language.
    for raw in 0..=u16::MAX {
        if let Some(kind) = SyntaxKind::from_raw(raw) {
            assert_eq!(
                kind.is_java_node(),
                JAVA_NODE_RANGE.contains(&raw),
                "{kind:?}"
            );
            assert_eq!(
                kind.is_kotlin_node(),
                KOTLIN_NODE_RANGE.contains(&raw),
                "{kind:?}"
            );
        }
    }
}

#[test]
fn kotlin_node_classification() {
    assert!(SyntaxKind::KT_SOURCE_FILE.is_kotlin_node());
    assert!(SyntaxKind::KT_CLASS_DECL.is_kotlin_node());
    assert!(SyntaxKind::KT_BINARY_EXPR.is_kotlin_node());
    assert!(SyntaxKind::KT_GETTER.is_kotlin_node());
    assert!(!SyntaxKind::IDENT.is_kotlin_node());
    assert!(!SyntaxKind::KT_FUN_KW.is_kotlin_node());
    assert!(!SyntaxKind::SOURCE_FILE.is_kotlin_node());
}

#[test]
fn kotlin_node_discriminant_values() {
    assert_eq!(SyntaxKind::KT_SOURCE_FILE as u16, 0x2000);
    assert_eq!(SyntaxKind::KT_CLASS_DECL as u16, 0x2010);
    assert_eq!(SyntaxKind::KT_BLOCK as u16, 0x2020);
    assert_eq!(SyntaxKind::KT_BINARY_EXPR as u16, 0x2030);
    assert_eq!(SyntaxKind::KT_NULLABLE_TYPE as u16, 0x2050);
    assert_eq!(SyntaxKind::KT_WHEN_SUBJECT as u16, 0x2060);
    assert_eq!(SyntaxKind::KT_NAME as u16, 0x2070);
    assert_eq!(SyntaxKind::KT_WHEN_GUARD as u16, 0x208B);
}
