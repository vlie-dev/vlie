// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::SemanticTokensEdit;
use vlie_lsp::semantic::edit;

#[test]
fn a_delta_replaces_only_the_changed_groups() {
    let old = [0, 0, 5, 2, 1, 1, 2, 3, 11, 0, 0, 4, 3, 7, 0];
    let new = [0, 0, 5, 2, 1, 1, 2, 4, 11, 0, 0, 4, 3, 7, 0];
    assert_eq!(
        edit(&old, &new),
        [SemanticTokensEdit {
            start: 5,
            delete_count: 5,
            data: Some(vec![1, 2, 4, 11, 0]),
        }]
    );
    assert!(edit(&old, &old).is_empty());
    // A group appended at the end deletes nothing.
    let longer: Vec<u32> = old.iter().copied().chain([1, 0, 2, 7, 0]).collect();
    assert_eq!(
        edit(&old, &longer),
        [SemanticTokensEdit {
            start: 15,
            delete_count: 0,
            data: Some(vec![1, 0, 2, 7, 0]),
        }]
    );
}
