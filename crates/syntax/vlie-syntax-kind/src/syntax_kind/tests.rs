// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
