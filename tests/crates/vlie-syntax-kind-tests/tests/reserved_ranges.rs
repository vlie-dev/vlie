// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public syntax token taxonomy and classification tests.
//!
//! Reserved-range invariants (`REQ-1525`, `REQ-8002`, `REQ-8054`,
//! `REQ-9000`).

use vlie_test_support as _;

use vlie_syntax_kind::SyntaxKind;

#[test]
fn node_predicates_cover_full_reserved_blocks() {
    // The ranges are reserved by the syntax-kind format. Compare every
    // public kind to the format, independently of its implementation.
    let java_keywords = 0x0400..=0x04FF;
    let kotlin_keywords = 0x0500..=0x05FF;
    let scala_keywords = 0x0600..=0x06FF;
    let groovy_keywords = 0x0700..=0x07FF;
    let java_nodes = 0x1000..=0x1FFF;
    let kotlin_nodes = 0x2000..=0x2FFF;

    let mut java_node_count = 0usize;
    let mut kotlin_node_count = 0usize;
    for raw in 0..=u16::MAX {
        let Some(kind) = SyntaxKind::from_raw(raw) else {
            continue;
        };
        let spelling = format!("{kind:?}");
        assert_eq!(
            kind.is_kotlin_node(),
            kotlin_nodes.contains(&raw),
            "{kind:?} ({raw:#06x})"
        );
        if java_nodes.contains(&raw) {
            java_node_count += 1;
            assert!(
                !spelling.starts_with("KT_"),
                "Java node {spelling} ({raw:#06x}) must not carry KT_ prefix"
            );
        }
        if kotlin_nodes.contains(&raw) {
            kotlin_node_count += 1;
            assert!(
                spelling.starts_with("KT_"),
                "Kotlin node {spelling} ({raw:#06x}) must carry KT_ prefix"
            );
        }
        if kotlin_keywords.contains(&raw) {
            assert!(
                spelling.starts_with("KT_") && spelling.ends_with("_KW"),
                "Kotlin keyword {spelling} ({raw:#06x})"
            );
        }
        if java_keywords.contains(&raw) {
            assert!(
                !spelling.starts_with("KT_")
                    && !spelling.starts_with("SC_")
                    && !spelling.starts_with("GR_")
                    && spelling.ends_with("_KW"),
                "Java keyword {spelling} ({raw:#06x})"
            );
        }
        if scala_keywords.contains(&raw) {
            assert!(
                spelling.starts_with("SC_") && spelling.ends_with("_KW"),
                "Scala keyword {spelling} ({raw:#06x})"
            );
        }
        if groovy_keywords.contains(&raw) {
            assert!(
                spelling.starts_with("GR_") && spelling.ends_with("_KW"),
                "Groovy keyword {spelling} ({raw:#06x})"
            );
        }
    }
    assert!(java_node_count > 0);
    assert!(kotlin_node_count > 0);
}

#[test]
fn language_ranges_are_pairwise_disjoint_and_exhaustive() {
    let blocks = [
        ("meta", 0x0000_u16..=0x00FF),
        ("literals", 0x0100..=0x01FF),
        ("structural", 0x0200..=0x02FF),
        ("operators", 0x0300..=0x03FF),
        ("java_kw", 0x0400..=0x04FF),
        ("kotlin_kw", 0x0500..=0x05FF),
        ("scala_kw", 0x0600..=0x06FF),
        ("groovy_kw", 0x0700..=0x07FF),
        ("java_nodes", 0x1000..=0x1FFF),
        ("kotlin_nodes", 0x2000..=0x2FFF),
    ];
    for raw in 0..=u16::MAX {
        let Some(kind) = SyntaxKind::from_raw(raw) else {
            continue;
        };
        let matching: Vec<&str> = blocks
            .iter()
            .filter(|(_, range)| range.contains(&raw))
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "{kind:?} ({raw:#06x}) matched blocks {matching:?}"
        );
    }
}
