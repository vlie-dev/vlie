// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public syntax token taxonomy, `Token`, and classification predicate tests
//! (`REQ-1525`, `REQ-8002`, `REQ-8054`, `REQ-8995`, `REQ-9000`, `REQ-9008`).

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem;

use vlie_syntax_kind::{SyntaxKind, Token};
use vlie_test_support as _;

fn all_defined_kinds() -> Vec<SyntaxKind> {
    (0..=u16::MAX).filter_map(SyntaxKind::from_raw).collect()
}

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn syntax_kind_is_u16() {
    assert_eq!(mem::size_of::<SyntaxKind>(), 2);
    assert_eq!(mem::align_of::<SyntaxKind>(), 2);
}

#[test]
fn token_layout_and_construction() {
    assert_eq!(mem::size_of::<Token>(), 8);
    assert_eq!(mem::align_of::<Token>(), 4);

    for (kind, len) in [
        (SyntaxKind::WHITESPACE, 0),
        (SyntaxKind::IDENT, 1),
        (SyntaxKind::STRING_LITERAL, 42),
        (SyntaxKind::KT_SOURCE_FILE, u32::MAX),
    ] {
        let token = Token::new(kind, len);
        assert_eq!(token.kind, kind);
        assert_eq!(token.len, len);
        let copied = token;
        assert_eq!(copied, token);
        assert_eq!(hash_of(&copied), hash_of(&token));
        assert_eq!(
            format!("{token:?}"),
            format!("Token {{ kind: {kind:?}, len: {len} }}")
        );
    }

    assert_ne!(
        Token::new(SyntaxKind::IDENT, 3),
        Token::new(SyntaxKind::IDENT, 4)
    );
    assert_ne!(
        Token::new(SyntaxKind::IDENT, 3),
        Token::new(SyntaxKind::INT_LITERAL, 3)
    );
}

#[test]
fn from_raw_maps_every_variant_and_rejects_gaps() {
    let kinds = all_defined_kinds();
    assert_eq!(kinds.len(), 475);

    for &kind in &kinds {
        let raw = kind as u16;
        assert_eq!(SyntaxKind::from_raw(raw), Some(kind), "raw: {raw:#06x}");
    }

    // Specific gap boundaries between and inside hex-aligned blocks.
    for gap in [
        0x0009,
        0x001F,
        0x0025,
        0x00FF,
        0x0118,
        0x01FF,
        0x020F,
        0x0240,
        0x027F,
        0x028D,
        0x02FF,
        0x0326,
        0x0327,
        0x0328,
        0x033C,
        0x03FF,
        0x0432,
        0x04FF,
        0x051D,
        0x05FF,
        0x062C,
        0x06FF,
        0x072A,
        0x0800,
        0x08FF,
        0x0FFF,
        0x1072,
        0x109A,
        0x1FFF,
        0x2001,
        0x2004,
        0x2012,
        0x207A,
        0x207E,
        0x208A,
        0x20B1,
        0x2FFF,
        0x3000,
        0x5FFF,
        u16::MAX,
    ] {
        assert_eq!(SyntaxKind::from_raw(gap), None, "gap: {gap:#06x}");
    }
    assert_eq!(SyntaxKind::from_raw(0x0008), Some(SyntaxKind::ERROR));
}

#[test]
fn ordering_and_hashing_agree_with_discriminants() {
    let kinds = all_defined_kinds();
    let mut seen_hashes = BTreeSet::new();
    for pair in kinds.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!((a as u16) < (b as u16), "{a:?} vs {b:?}");
        assert!(a < b, "{a:?} < {b:?}");
        assert_ne!(a, b);
    }
    for kind in &kinds {
        assert_eq!(
            hash_of(kind),
            hash_of(&SyntaxKind::from_raw(*kind as u16).unwrap())
        );
        seen_hashes.insert(hash_of(kind));
    }
    assert_eq!(seen_hashes.len(), kinds.len());
}

#[test]
fn classification_predicates_match_exact_sets_across_all_variants() {
    let expected_trivia = [
        SyntaxKind::WHITESPACE,
        SyntaxKind::NEWLINE,
        SyntaxKind::LINE_COMMENT,
        SyntaxKind::BLOCK_COMMENT,
        SyntaxKind::DOC_COMMENT,
    ];
    let expected_type_param_owners = [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::INTERFACE_DECL,
        SyntaxKind::ENUM_DECL,
        SyntaxKind::RECORD_DECL,
        SyntaxKind::ANNOTATION_DECL,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::KT_CLASS_DECL,
        SyntaxKind::KT_OBJECT_DECL,
        SyntaxKind::KT_TYPEALIAS_DECL,
        SyntaxKind::KT_FUN_DECL,
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR,
        SyntaxKind::KT_PROPERTY_DECL,
    ];

    let mut trivia_count = 0usize;
    let mut literal_count = 0usize;
    let mut keyword_count = 0usize;
    let mut kotlin_node_count = 0usize;
    let mut owner_count = 0usize;

    for kind in all_defined_kinds() {
        let raw = kind as u16;
        let is_trivia = kind.is_trivia();
        let is_literal = kind.is_literal();
        let is_keyword = kind.is_keyword();
        let is_kotlin_node = kind.is_kotlin_node();
        let owns_tp = kind.owns_type_param_list();

        assert_eq!(is_trivia, expected_trivia.contains(&kind), "{kind:?}");
        assert_eq!(is_literal, (0x0100..=0x01FF).contains(&raw), "{kind:?}");
        assert_eq!(is_keyword, (0x0400..=0x08FF).contains(&raw), "{kind:?}");
        assert_eq!(is_kotlin_node, (0x2000..=0x2FFF).contains(&raw), "{kind:?}");
        assert_eq!(
            owns_tp,
            expected_type_param_owners.contains(&kind),
            "{kind:?}"
        );

        // Token and node category predicates are mutually exclusive.
        let categories = usize::from(is_trivia)
            + usize::from(is_literal)
            + usize::from(is_keyword)
            + usize::from(is_kotlin_node);
        assert!(
            categories <= 1,
            "{kind:?} matched multiple categories: trivia={is_trivia} literal={is_literal} kw={is_keyword} kt_node={is_kotlin_node}"
        );

        // Every type-parameter owner is a Java or Kotlin composite node.
        if owns_tp {
            assert!(
                (0x1000..=0x1FFF).contains(&raw) || is_kotlin_node,
                "owner {kind:?} must be a composite node"
            );
        }

        trivia_count += usize::from(is_trivia);
        literal_count += usize::from(is_literal);
        keyword_count += usize::from(is_keyword);
        kotlin_node_count += usize::from(is_kotlin_node);
        owner_count += usize::from(owns_tp);
    }

    assert_eq!(trivia_count, expected_trivia.len());
    assert_eq!(owner_count, expected_type_param_owners.len());
    assert!(literal_count >= 20);
    assert!(keyword_count >= 150);
    assert!(kotlin_node_count >= 80);
}

#[test]
fn non_trivia_meta_tokens_are_not_trivia() {
    for kind in [
        SyntaxKind::BOM,
        SyntaxKind::SHEBANG,
        SyntaxKind::EOF,
        SyntaxKind::ERROR,
        SyntaxKind::INDENT,
        SyntaxKind::OUTDENT,
        SyntaxKind::SIGNIFICANT_NEWLINE,
        SyntaxKind::BLOCK_STUB,
        SyntaxKind::EXPRESSION_BODY_STUB,
    ] {
        assert!(!kind.is_trivia(), "{kind:?} must not be trivia");
        assert!(!kind.is_literal(), "{kind:?}");
        assert!(!kind.is_keyword(), "{kind:?}");
        assert!(!kind.is_kotlin_node(), "{kind:?}");
        assert!(!kind.owns_type_param_list(), "{kind:?}");
    }
}

#[test]
fn java_and_kotlin_keywords_have_distinct_variants() {
    for (java, kotlin) in [
        (SyntaxKind::CLASS_KW, SyntaxKind::KT_CLASS_KW),
        (SyntaxKind::IF_KW, SyntaxKind::KT_IF_KW),
        (SyntaxKind::ELSE_KW, SyntaxKind::KT_ELSE_KW),
        (SyntaxKind::FOR_KW, SyntaxKind::KT_FOR_KW),
        (SyntaxKind::WHILE_KW, SyntaxKind::KT_WHILE_KW),
        (SyntaxKind::DO_KW, SyntaxKind::KT_DO_KW),
        (SyntaxKind::RETURN_KW, SyntaxKind::KT_RETURN_KW),
        (SyntaxKind::TRY_KW, SyntaxKind::KT_TRY_KW),
        (SyntaxKind::THROW_KW, SyntaxKind::KT_THROW_KW),
        (SyntaxKind::PACKAGE_KW, SyntaxKind::KT_PACKAGE_KW),
        (SyntaxKind::INTERFACE_KW, SyntaxKind::KT_INTERFACE_KW),
        (SyntaxKind::THIS_KW, SyntaxKind::KT_THIS_KW),
        (SyntaxKind::SUPER_KW, SyntaxKind::KT_SUPER_KW),
    ] {
        assert_ne!(java, kotlin);
        assert!(java.is_keyword());
        assert!(kotlin.is_keyword());
        assert!((0x0400..=0x04FF).contains(&(java as u16)));
        assert!((0x0500..=0x05FF).contains(&(kotlin as u16)));
    }
}

#[test]
fn discriminant_block_anchors() {
    assert_eq!(SyntaxKind::WHITESPACE as u16, 0x0000);
    assert_eq!(SyntaxKind::BLOCK_STUB as u16, 0x0023);
    assert_eq!(SyntaxKind::EXPRESSION_BODY_STUB as u16, 0x0024);
    assert_eq!(SyntaxKind::INT_LITERAL as u16, 0x0100);
    assert_eq!(SyntaxKind::UINT_LITERAL as u16, 0x0116);
    assert_eq!(SyntaxKind::ULONG_LITERAL as u16, 0x0117);
    assert_eq!(SyntaxKind::IDENT as u16, 0x0200);
    assert_eq!(SyntaxKind::DOUBLE_SEMICOLON as u16, 0x023F);
    assert_eq!(SyntaxKind::PLUS as u16, 0x0300);
    assert_eq!(SyntaxKind::ELLIPSIS as u16, 0x033B);
    assert_eq!(SyntaxKind::ABSTRACT_KW as u16, 0x0400);
    assert_eq!(SyntaxKind::WHILE_KW as u16, 0x0431);
    assert_eq!(SyntaxKind::KT_AS_KW as u16, 0x0500);
    assert_eq!(SyntaxKind::KT_AS_SAFE_KW as u16, 0x051C);
    assert_eq!(SyntaxKind::SC_ABSTRACT_KW as u16, 0x0600);
    assert_eq!(SyntaxKind::GR_AS_KW as u16, 0x0700);
    assert_eq!(SyntaxKind::SOURCE_FILE as u16, 0x1000);
    assert_eq!(SyntaxKind::CLASS_DECL as u16, 0x1010);
    assert_eq!(SyntaxKind::BLOCK as u16, 0x1020);
    assert_eq!(SyntaxKind::BINARY_EXPR as u16, 0x1040);
    assert_eq!(SyntaxKind::PRIMITIVE_TYPE as u16, 0x1060);
    assert_eq!(SyntaxKind::TYPE_PATTERN as u16, 0x1070);
    assert_eq!(SyntaxKind::NAME as u16, 0x1080);
    assert_eq!(SyntaxKind::MODULE_BODY as u16, 0x1099);
    assert_eq!(SyntaxKind::KT_SOURCE_FILE as u16, 0x2000);
    assert_eq!(SyntaxKind::KT_CLASS_DECL as u16, 0x2010);
    assert_eq!(SyntaxKind::KT_BLOCK as u16, 0x2020);
    assert_eq!(SyntaxKind::KT_BINARY_EXPR as u16, 0x2030);
    assert_eq!(SyntaxKind::KT_NULLABLE_TYPE as u16, 0x2050);
    assert_eq!(SyntaxKind::KT_WHEN_SUBJECT as u16, 0x2060);
    assert_eq!(SyntaxKind::KT_NAME as u16, 0x2070);
    assert_eq!(SyntaxKind::KT_WHEN_GUARD as u16, 0x208B);
    assert_eq!(SyntaxKind::KT_BACKING_FIELD as u16, 0x20B0);
}
