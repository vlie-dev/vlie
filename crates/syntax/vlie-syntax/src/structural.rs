// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structural CST check that corpus verification and `--strict` share.
//!
//! A tree derives the range of every node and token from the lengths below it,
//! so its ranges are contiguous and ordered by construction. What a parser can
//! get wrong is the kind it gives a node.

use crate::SyntaxNode;

/// Checks that no node below `root` has the kind of a trivia token.
/// Returns every violation as a human-readable message.
pub fn validate_cst(root: &SyntaxNode) -> Vec<String> {
    root.descendants()
        .filter(|node| node.kind().is_trivia())
        .filter_map(|node| {
            Some(format!(
                "HIER trivia kind {:?} appears as composite node under {:?}",
                node.kind(),
                node.parent()?.kind()
            ))
        })
        .collect()
}
