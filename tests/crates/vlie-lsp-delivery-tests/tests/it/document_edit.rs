// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which retained diagnostic reports an edit of a document invalidates.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use vlie_analysis::UnitReport;
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::DiagnosticCache;
use vlie_lsp_delivery::document_edit::{capture_surfaces_for_edit, finish_diagnostic_cache_edit};
use vlie_salsa::{AvailabilityLevel, VfsChange};

use crate::support::Workspace;

const LEVEL: AvailabilityLevel = AvailabilityLevel::FullSemantic;

/// A clean report of `file`, as a pull worker prepares it for the cache at
/// `generation`, and whether the cache took it.
fn insert(
    cache: &Mutex<DiagnosticCache>,
    generation: u64,
    workspace: &Workspace,
    file: FileId,
) -> bool {
    let report = UnitReport {
        unit: workspace.db.lookup_file(file).unwrap(),
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    let (id, prepared) = DiagnosticCache::prepare_report(&workspace.db, &report);
    cache
        .lock()
        .insert_prepared_if_generation(generation, id, prepared, LEVEL)
}

/// A cache that holds a report of each of `files`.
fn cache_of(workspace: &Workspace, files: &[FileId]) -> Mutex<DiagnosticCache> {
    let cache = Mutex::new(DiagnosticCache::new());
    for &file in files {
        assert!(insert(&cache, 0, workspace, file));
    }
    cache
}

/// Which of `files` the cache holds a report of.
fn held(cache: &Mutex<DiagnosticCache>, files: &[FileId]) -> Vec<bool> {
    let cache = cache.lock();
    files
        .iter()
        .map(|&file| cache.get(file, LEVEL).is_some())
        .collect()
}

/// Edit the views `edited`, which `change` writes, as a session does.
fn edit(
    workspace: &mut Workspace,
    cache: &Mutex<DiagnosticCache>,
    edited: &[FileId],
    change: impl FnOnce(&mut Workspace),
) {
    let before = capture_surfaces_for_edit(&workspace.db, cache, edited);
    change(workspace);
    finish_diagnostic_cache_edit(&workspace.db, cache, edited, before.as_deref());
}

/// REQ-1304: an edit of a body drops the edited file's report alone, and an
/// edit of a declaration drops every report, because any file can read it.
/// The edited file need not have a report itself.
#[test]
fn an_edit_drops_the_reports_it_can_change() {
    for (path, text, body, declaration) in [
        (
            "/w/A.java",
            "class A { int f() { return 1; } }",
            "class A { int f() { return 2; } }",
            "class A { long f() { return 1; } }",
        ),
        (
            "/w/a.kt",
            "class A { fun f(): Int { return 1 } }",
            "class A { fun f(): Int { return 2 } }",
            "class A { fun f(): Long { return 1 } }",
        ),
    ] {
        for cached in [true, false] {
            for (edited, other_kept) in [(body, true), (declaration, false)] {
                let mut workspace = Workspace::new();
                let file = workspace.add(path, text);
                let other = workspace.add("/w/Other.java", "class Other {}");
                let files = [file, other];
                let cache = cache_of(&workspace, if cached { &files } else { &files[1..] });
                edit(&mut workspace, &cache, &[file], |workspace| {
                    workspace.edit(file, edited);
                });
                assert_eq!(
                    held(&cache, &files),
                    [false, other_kept],
                    "{edited}, cached: {cached}"
                );
            }
        }
    }
}

/// REQ-1304: a report computed on the text before an edit can't enter the
/// cache after it, whichever part of the file the edit changed.
#[test]
fn a_report_that_outlives_its_edit_is_refused() {
    for edited in ["class A { int f() { return 2; } }", "class A {}"] {
        let mut workspace = Workspace::new();
        let file = workspace.add("/w/A.java", "class A { int f() { return 1; } }");
        let cache = cache_of(&workspace, &[file]);
        let planned = cache.lock().generation();
        edit(&mut workspace, &cache, &[file], |workspace| {
            workspace.edit(file, edited);
        });
        assert!(!insert(&cache, planned, &workspace, file), "{edited}");
        let current = cache.lock().generation();
        assert!(insert(&cache, current, &workspace, file), "{edited}");
    }
}

/// REQ-1304: if the cache is empty when an edit starts, a pull worker can
/// still store a report of the old text before the edit moves the
/// generation on. The edit drops it, so the next pull analyzes the new text.
#[test]
fn an_edit_of_an_empty_cache_drops_a_report_that_raced_it() {
    let mut workspace = Workspace::new();
    let file = workspace.add("/w/Race.java", "class Race { int f() { return 1; } }");
    let cache = Mutex::new(DiagnosticCache::new());
    edit(&mut workspace, &cache, &[file], |workspace| {
        assert!(insert(&cache, 0, workspace, file));
        workspace.edit(file, "class Race { int f() { return 1 } }");
    });
    assert_eq!(held(&cache, &[file]), [false]);
}

/// A view whose declarations can't be compared, because the database lacks
/// it before the edit or after it, may have changed for every file.
#[test]
fn a_view_that_comes_or_goes_drops_every_report() {
    let text = "class A {}";
    for arrives in [true, false] {
        let mut workspace = Workspace::new();
        let other = workspace.add("/w/Other.java", "class Other {}");
        let file = workspace.add("/w/A.java", text);
        let view = if arrives {
            workspace.vfs.add_view(file)
        } else {
            workspace.add_view(file, "/w/A.java", text)
        };
        let cache = cache_of(&workspace, &[other]);
        edit(&mut workspace, &cache, &[file, view], |workspace| {
            workspace.edit(file, "class A { }");
            let change = if arrives {
                VfsChange::create(
                    view,
                    "class A { }".into(),
                    vlie_core::Language::Java,
                    "/w/A.java".into(),
                    salsa::Durability::LOW,
                )
            } else {
                VfsChange::delete(view)
            };
            vlie_salsa::apply_vfs_changes(&mut workspace.db, &[change]);
        });
        assert_eq!(held(&cache, &[other]), [false], "arrives: {arrives}");
    }
}

/// An edit of a file with several views compares each of them, so one that
/// differs is enough to drop every report.
#[test]
fn every_view_of_the_edited_file_is_compared() {
    let mut workspace = Workspace::new();
    let other = workspace.add("/w/Other.java", "class Other {}");
    let file = workspace.add("/w/A.java", "class A {}");
    let view = workspace.add_view(file, "/w/A.java", "class A {}");
    let all = [other, file, view];
    let cache = cache_of(&workspace, &all);
    edit(&mut workspace, &cache, &[file, view], |workspace| {
        for id in [file, view] {
            workspace.edit(id, "class A { }");
        }
    });
    assert_eq!(held(&cache, &all), [true, false, false]);

    let current = cache.lock().generation();
    for id in [file, view] {
        assert!(insert(&cache, current, &workspace, id));
    }
    edit(&mut workspace, &cache, &[file, view], |workspace| {
        workspace.edit(view, "class A { int n; }");
    });
    assert_eq!(held(&cache, &all), [false; 3]);
}
