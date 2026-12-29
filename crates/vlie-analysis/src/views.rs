// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Merging the diagnostics of a file several compilations compile
//! (SPC-0240).
//!
//! A source file that two compilations compile, such as a module's `main`
//! and its `test`, has one [`FileId`] view per compilation, and each view
//! reports its own diagnostics. `vlie check` and the language server show
//! the file once, so both merge the views here: a diagnostic every view
//! reports appears once with no label, and one only some views report
//! appears once with the compilations that report it.

use vlie_common::FileId;
use vlie_salsa::Db;

/// The label of each of a file's compilation `views`, in their order: the
/// compilation's name, as `module:name` when the views span several build
/// modules, or empty for a view no compilation claims.
pub fn view_labels(db: &dyn Db, views: &[FileId]) -> Vec<String> {
    let compilations = db.file_compilations();
    let of: Vec<_> = views
        .iter()
        .map(|&view| compilations.and_then(|c| c.compilation_of(db, view)))
        .collect();
    let first_module = of.iter().flatten().next().map(|c| &c.module);
    let multi_module = of.iter().flatten().any(|c| Some(&c.module) != first_module);
    of.into_iter()
        .map(|compilation| match compilation {
            Some(c) if multi_module => format!("{}:{}", c.module, c.name),
            Some(c) => c.name.to_string(),
            None => String::new(),
        })
        .collect()
}

/// Merge what a file's views report into one list, in the order of each
/// item's first report.
///
/// `reported` pairs each item with the index of the view that reported it
/// into `labels`, which [`view_labels`] gives, and `same` says whether two
/// items are one diagnostic. Each merged item carries the sorted labels of
/// the views that report it when only some do, and no label when every
/// view does. A file with one view keeps every item as reported, unlabelled.
pub fn merge_views<T>(
    labels: &[String],
    reported: impl IntoIterator<Item = (usize, T)>,
    same: impl Fn(&T, &T) -> bool,
    combine: impl Fn(&mut T, T),
) -> Vec<(T, Vec<String>)> {
    if labels.len() <= 1 {
        return reported
            .into_iter()
            .map(|(_, item)| (item, Vec::new()))
            .collect();
    }
    let mut merged: Vec<(T, Vec<usize>)> = Vec::new();
    for (view, item) in reported {
        match merged
            .iter_mut()
            .find(|(existing, _)| same(existing, &item))
        {
            Some((existing, seen)) => {
                combine(existing, item);
                if !seen.contains(&view) {
                    seen.push(view);
                }
            }
            None => merged.push((item, vec![view])),
        }
    }
    let views = labels.len();
    merged
        .into_iter()
        .map(|(item, seen)| {
            let mut names = if seen.len() >= views {
                Vec::new()
            } else {
                let mut names: Vec<String> = seen
                    .into_iter()
                    .map(|view| labels.get(view).cloned().unwrap_or_default())
                    .collect();
                names.sort();
                names.dedup();
                names
            };
            names.shrink_to_fit();
            (item, names)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let db = vlie_salsa::TestDb::new();
        assert_eq!(view_labels(db.db(), &[FileId::new(0)]), vec![String::new()]);
    }

    #[test]
    fn duplicate_view_labels_still_unlabel_when_every_view_reports() {
        let labels = vec![String::new(), String::new()];
        let merged = merge_views(&labels, [(0, 'a'), (1, 'a')], |a, b| a == b, |_, _| {});
        assert_eq!(merged, vec![('a', Vec::new())]);
    }
}
