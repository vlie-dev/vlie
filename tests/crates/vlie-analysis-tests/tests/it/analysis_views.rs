// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::views::{merge_views, view_labels};
use vlie_core::FileId;

fn labels() -> Vec<String> {
    vec!["main".to_owned(), "test".to_owned()]
}

#[test]
fn an_item_every_view_reports_appears_once_unlabelled() {
    let merged = merge_views(&labels(), [(0, 'a'), (1, 'a')], |a, b| a == b, |_, _| {});
    assert_eq!(merged, vec![('a', Vec::new())]);
}

#[test]
fn an_item_some_views_report_carries_their_labels() {
    let merged = merge_views(
        &labels(),
        [(1, 'b'), (0, 'a'), (1, 'a')],
        |a, b| a == b,
        |_, _| {},
    );
    assert_eq!(
        merged,
        vec![('b', vec!["test".to_owned()]), ('a', Vec::new())]
    );
}

#[test]
fn a_single_view_keeps_every_item() {
    let merged = merge_views(
        &["main".to_owned()],
        [(0, 'a'), (0, 'a')],
        |a, b| a == b,
        |_, _| {},
    );
    assert_eq!(merged, vec![('a', Vec::new()), ('a', Vec::new())]);
}

#[test]
fn a_view_no_compilation_claims_has_an_empty_label() {
    let db = vlie_test_mocks::TestDb::new();
    assert_eq!(view_labels(db.db(), &[FileId::new(0)]), vec![String::new()]);
}

#[test]
fn duplicate_view_labels_still_unlabel_when_every_view_reports() {
    let labels = vec![String::new(), String::new()];
    let merged = merge_views(&labels, [(0, 'a'), (1, 'a')], |a, b| a == b, |_, _| {});
    assert_eq!(merged, vec![('a', Vec::new())]);
}
