// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which open documents a save publishes again.

use std::collections::BTreeMap;
use std::path::Path;

use vlie_core::FileId;
use vlie_lsp_delivery::Delivery;
use vlie_lsp_delivery::declarations::republished_on_save;
use vlie_salsa::{Compilation, CompilationId, FileCompilations};

use crate::support::{Workspace, gone, uri};

/// The documents a save of `file` republishes, in id order.
fn save(delivery: &mut Delivery, workspace: &Workspace, file: FileId) -> Vec<FileId> {
    let mut republished: Vec<_> = republished_on_save(
        delivery,
        &workspace.db,
        &workspace.vfs,
        &workspace.open,
        file,
    )
    .into_iter()
    .collect();
    republished.sort();
    republished
}

/// Open `file` as a session does.
fn open(delivery: &mut Delivery, workspace: &mut Workspace, file: FileId) {
    workspace.open(file, 1);
    delivery.remember_opened(&workspace.db, file);
}

/// REQ-9830: a save that changes only a body republishes no other open
/// document, and one that changes a declaration republishes every document
/// that can read it, once.
#[test]
fn a_save_republishes_others_only_when_declarations_change() {
    for (path, one, two, long) in [
        (
            "/w/A.java",
            "class A { int f() { return 1; } }\n",
            "class A { int f() { return 2; } }\n",
            "class A { long f() { return 2; } }\n",
        ),
        (
            "/w/a.kt",
            "class A { fun f(): Int { return 1 } }\n",
            "class A { fun f(): Int { return 2 } }\n",
            "class A { fun f(): Long { return 2 } }\n",
        ),
    ] {
        let mut workspace = Workspace::new();
        let mut delivery = Delivery::default();
        let a = workspace.add(path, one);
        let b = workspace.add(
            "/w/B.java",
            "class B { long g() { return new A().f(); } }\n",
        );
        let closed = workspace.add("/w/Closed.java", "class Closed {}\n");
        for file in [a, b] {
            open(&mut delivery, &mut workspace, file);
        }
        assert_eq!(delivery.last_active, Some(b));
        for (text, republished) in [
            (two, vec![]),
            (long, vec![b]),
            // The others were published against that save's declarations.
            (long, vec![]),
            (one, vec![b]),
        ] {
            workspace.edit(a, text);
            let saved = save(&mut delivery, &workspace, a);
            assert!(!saved.contains(&closed));
            assert_eq!(saved, republished, "{path}: {text}");
        }
    }
}

/// A close forgets the declarations the document was published against, so
/// a save after it opens again compares with what it opened with.
#[test]
fn a_reopened_document_has_a_new_baseline() {
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let a = workspace.add("/w/A.java", "class A {}");
    let b = workspace.add("/w/B.java", "class B {}");
    for file in [a, b] {
        open(&mut delivery, &mut workspace, file);
    }
    let path = Path::new("/w/A.java");
    delivery.close_document(&gone(), a, uri("/w/A.java"), true, false, path);
    workspace.close(a);
    workspace.edit(a, "class A { int n; }");
    open(&mut delivery, &mut workspace, a);
    assert_eq!(save(&mut delivery, &workspace, a), []);

    // Without a baseline nothing says what the others were published with.
    delivery.close_document(&gone(), a, uri("/w/A.java"), true, false, path);
    assert_eq!(save(&mut delivery, &workspace, a), [b]);
}

/// A save of a file the database doesn't hold, as of a document that isn't
/// source, republishes nothing.
#[test]
fn a_file_without_source_republishes_nothing() {
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let unheld = workspace.name("/w/Unheld.java");
    let other = workspace.add("/w/B.java", "class B {}");
    for file in [unheld, other] {
        open(&mut delivery, &mut workspace, file);
    }
    assert_eq!(save(&mut delivery, &workspace, unheld), []);
}

/// REQ-9830: a save republishes the documents whose compilation is the
/// saved file's or depends on it, by any of the views of either file.
#[test]
fn a_save_reaches_the_compilations_that_read_the_file() {
    let mut workspace = Workspace::new();
    let text = "class A {}";
    let [core, same, user, apart, shared] = [
        "/w/core/A.java",
        "/w/core/B.java",
        "/w/app/C.java",
        "/w/apart/D.java",
        "/w/shared/E.java",
    ]
    .map(|path| workspace.add(path, text));
    let shared_in_app = workspace.add_view(shared, "/w/shared/E.java", text);
    let id = |name: &str| CompilationId {
        module: "w".into(),
        name: name.into(),
    };
    let compilations = FileCompilations::new(
        &workspace.db,
        BTreeMap::from([
            (core, id("core")),
            (same, id("core")),
            (user, id("app")),
            (apart, id("apart")),
            (shared, id("apart")),
            (shared_in_app, id("app")),
        ]),
        BTreeMap::from([
            (id("core"), Compilation::default()),
            (id("apart"), Compilation::default()),
            (
                id("app"),
                Compilation {
                    depends_on: vec![id("core")],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    workspace.db.set_file_compilations(compilations);
    for file in [core, same, user, apart, shared] {
        workspace.open(file, 1);
    }
    for (saved, republished) in [
        (core, vec![same, user, shared]),
        (user, vec![shared]),
        (apart, vec![shared]),
        // Each view of the saved file is declared to its own readers.
        (shared, vec![user, apart]),
    ] {
        let mut delivery = Delivery::default();
        assert_eq!(
            save(&mut delivery, &workspace, saved),
            republished,
            "{}",
            workspace.vfs.file_path(saved).display()
        );
    }
}
