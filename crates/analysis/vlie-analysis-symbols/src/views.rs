// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Merging the diagnostics of a file several compilations compile
//! (SPC-0240).
//!
//! A source file that two compilations compile, such as a module's `main`
//! and its `test`, has one [`FileId`](vlie_core::FileId) view per compilation, and each view
//! reports its own diagnostics. `vlie check` and the language server show
//! the file once, so both merge the views here: a diagnostic every view
//! reports appears once with no label, and one only some views report
//! appears once with the compilations that report it.

use vlie_core::FileId;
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
