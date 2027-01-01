// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_workspace_indexing::file_progress_percentage;

#[test]
fn indexing_percentage_handles_large_counts_and_clamps() {
    assert_eq!(
        file_progress_percentage(usize::MAX, usize::MAX / 2, 0, 1),
        49
    );
    assert_eq!(file_progress_percentage(usize::MAX, usize::MAX, 0, 1), 100);
    assert_eq!(file_progress_percentage(1, usize::MAX, 0, 1), 100);
    assert_eq!(file_progress_percentage(0, usize::MAX, 0, 1), 100);
    assert_eq!(file_progress_percentage(1, 0, 0, 0), 0);
    assert_eq!(file_progress_percentage(0, 0, usize::MAX, 2), 100);
}
