// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public syntax token taxonomy and classification tests.

use vlie_syntax_kind::SyntaxKind;

#[test]
fn node_predicates_cover_full_reserved_blocks() {
    // The ranges are reserved by the syntax-kind format. Compare every
    // public kind to the format, independently of its implementation.
    let java = 0x1000..=0x1FFF;
    let kotlin = 0x2000..=0x2FFF;
    // Every defined kind in a block is classified by its language.
    for raw in 0..=u16::MAX {
        if let Some(kind) = SyntaxKind::from_raw(raw) {
            assert_eq!(
                kind.is_java_node(),
                java.contains(&raw),
                "{kind:?}"
            );
            assert_eq!(
                kind.is_kotlin_node(),
                kotlin.contains(&raw),
                "{kind:?}"
            );
        }
    }
}
