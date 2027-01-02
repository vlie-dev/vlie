// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The share of the files read, over all folders (REQ-8808).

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

/// The share is rounded down, so 100 says that every file is read.
#[test]
fn only_the_last_file_completes_the_percentage() {
    assert_eq!(file_progress_percentage(3, 0, 0, 1), 0);
    assert_eq!(file_progress_percentage(3, 1, 0, 1), 33);
    assert_eq!(file_progress_percentage(3, 2, 0, 1), 66);
    assert_eq!(file_progress_percentage(1000, 9, 0, 1), 0);
    assert_eq!(file_progress_percentage(1000, 10, 0, 1), 1);
    assert_eq!(file_progress_percentage(1000, 999, 0, 1), 99);
    assert_eq!(file_progress_percentage(1000, 1000, 0, 1), 100);
}

/// Each folder has an equal share, and the next one goes on where the last
/// one ended. A folder without a file is complete.
#[test]
fn folders_share_the_percentage_without_going_back() {
    assert_eq!(file_progress_percentage(5, 5, 0, 2), 50);
    assert_eq!(file_progress_percentage(5, 0, 1, 2), 50);
    assert_eq!(file_progress_percentage(3, 2, 1, 3), 55);
    assert_eq!(file_progress_percentage(0, 0, 1, 3), 66);
    assert_eq!(file_progress_percentage(3, 2, 2, 3), 88);
    assert_eq!(file_progress_percentage(3, 3, 2, 3), 100);
    assert_eq!(file_progress_percentage(3, 0, 3, 3), 100);
}
