// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::path::{Path, PathBuf};
use vlie_core::{JavaVersion, Language};
use vlie_ide_rename::file_moves::PackageName;
use vlie_lsp::{
    file_ops::{destination_package, file_moves, new_file_text_in_workspace},
    uri,
};
use vlie_vfs::{FileLanguage, Vfs};

/// REQ-9865, REQ-9866: batch planning visits the selected physical
/// sources and coalesces nested exact requests with directory moves.
#[test]
fn file_ops_plan_overlaps_and_language_packages_large_batch() {
    let directory = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(directory.path());
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots.push(root.clone());
    let mut files = Vec::new();
    let mut expected = Vec::new();
    for index in 0..64 {
        let old = root.join(format!("p{index}"));
        let new = root.join(format!("q{index}"));
        let name = format!("C{index}.java");
        let path = old.join(&name);
        let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
        state.workspace.vfs.add_view(id);
        expected.push((
            id,
            PackageName::parse(&format!("q{index}"), Language::Java, JavaVersion::LATEST),
            None,
        ));
        files.push(json!({"oldUri": uri::from_path(&old), "newUri": uri::from_path(&new)}));
        files.push(
            json!({"oldUri": uri::from_path(&path), "newUri": uri::from_path(&new.join(&name))}),
        );
    }
    let case = root.join("Case.java");
    std::fs::write(&case, "class Case {}").unwrap();
    let id = state.workspace.vfs.intern_file(&case, FileLanguage::Java);
    files.push(
        json!({"oldUri": uri::from_path(&case), "newUri": uri::from_path(&root.join("case.java"))}),
    );
    expected.push((id, None, Some("case".to_owned())));
    for index in 0..2048 {
        state.workspace.vfs.intern_file(
            root.join(format!("unrelated/C{index}.java")),
            FileLanguage::Java,
        );
    }
    let params = serde_json::from_value(json!({"files": files})).unwrap();
    assert_eq!(file_moves(&state, &params).unwrap(), expected);
}

/// REQ-9867: a new file starts with the package its directory implies,
/// and a Java file with a class named after it.
#[test]
fn a_new_file_starts_with_its_package_and_class() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![
        PathBuf::from("/w/src/main/java"),
        PathBuf::from("/w/src/main/kotlin"),
    ];
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/com/acme/Foo.java"))
            .as_deref(),
        Some("package com.acme;\n\npublic class Foo {\n}\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/Top.java")).as_deref(),
        Some("public class Top {\n}\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/kotlin/com/acme/Util.kt"))
            .as_deref(),
        Some("package com.acme\n")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, Path::new("/w/src/main/java/1bad/X.java")),
        None
    );
    // A file whose name is no class name gets its package alone, so the
    // new file parses.
    for stem in ["bad-name", "class"] {
        assert_eq!(
            new_file_text_in_workspace(
                &state,
                &PathBuf::from(format!("/w/src/main/java/com/acme/{stem}.java"))
            )
            .as_deref(),
            Some("package com.acme;\n"),
            "{stem}"
        );
    }
}

/// REQ-9867: package lookup resolves symlinked workspace paths through their
/// canonical source root.
#[cfg(unix)]
#[test]
fn package_of_falls_back_to_canonical_path_for_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let real_root = dir.path().join("real/src/main/java");
    let pkg_dir = real_root.join("com/acme");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let link = dir.path().join("alias");
    std::os::unix::fs::symlink(dir.path().join("real"), &link).unwrap();

    let canonical_root = Vfs::canonical_path(&real_root);
    let aliased_file = link.join("src/main/java/com/acme/Foo.java");
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![canonical_root];
    assert_eq!(
        destination_package(&state, &aliased_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
    assert_eq!(
        new_file_text_in_workspace(&state, &aliased_file).as_deref(),
        Some("package com.acme;\n\npublic class Foo {\n}\n")
    );
}

/// REQ-9867: package lookup canonicalizes candidate source roots too, so a
/// deeper non-canonical source root wins over a shallower canonical
/// workspace catch-all root.
#[cfg(unix)]
#[test]
fn package_of_canonicalizes_non_canonical_source_roots() {
    let dir = tempfile::tempdir().unwrap();
    let real_workspace = dir.path().join("real");
    let real_root = real_workspace.join("src/main/java");
    let pkg_dir = real_root.join("com/acme");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let link = dir.path().join("alias");
    std::os::unix::fs::symlink(&real_workspace, &link).unwrap();

    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![
        link.join("src/main/java"),
        Vfs::canonical_path(&real_workspace),
    ];
    let canonical_file = Vfs::canonical_path(&real_root).join("com/acme/Foo.java");
    assert_eq!(
        destination_package(&state, &canonical_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
}

/// REQ-9867: package lookup matches Windows short-name, ordinary, verbatim,
/// and differently cased drive-letter paths against non-canonical roots.
#[cfg(windows)]
#[test]
fn package_of_matches_windows_short_ordinary_verbatim_and_drive_cases() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("Long Workspace Dir");
    let java_root = workspace.join("src").join("main").join("java");
    std::fs::create_dir_all(java_root.join("com").join("acme")).unwrap();

    let verbatim_ws = workspace.canonicalize().unwrap();
    let strip_verbatim = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let ordinary_root = strip_verbatim(&java_root.canonicalize().unwrap());
    let flipped_drive = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        let mut chars = text.chars();
        let first = chars.next().unwrap();
        let toggled = if first.is_ascii_uppercase() {
            first.to_ascii_lowercase()
        } else {
            first.to_ascii_uppercase()
        };
        PathBuf::from(format!("{toggled}{}", chars.as_str()))
    };

    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.source_roots = vec![ordinary_root.clone(), verbatim_ws];
    let verbatim_file = java_root
        .canonicalize()
        .unwrap()
        .join("com")
        .join("acme")
        .join("New.java");
    let flipped_file = flipped_drive(&ordinary_root)
        .join("com")
        .join("acme")
        .join("New.java");
    assert_eq!(
        destination_package(&state, &verbatim_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
    assert_eq!(
        destination_package(&state, &flipped_file)
            .map(|(name, _)| name.raw().to_owned())
            .as_deref(),
        Some("com.acme")
    );
}

fn serve_file_ops(
    root: &Path,
    files: Vec<(&'static str, &'static str)>,
    capabilities: serde_json::Value,
) -> vlie_lsp_tests::wire::Wire {
    use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
    let canonical = Vfs::canonical_path(root);
    let (client_io, server_io) = tokio::io::duplex(1 << 18);
    let (server_read, server_write) = tokio::io::split(server_io);
    let actor = vlie_lsp::session::WorkspaceActor::new().unwrap();
    let (session, _) = vlie_lsp::transport::Session::new(move |client| {
        client.filter().set_client(capabilities);
        let mut router = vlie_lsp::router(client);
        vlie_lsp_tests::state::seed_in_memory_workspace(
            router.state_mut(),
            &canonical,
            &files,
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );
        vlie_lsp::session::SessionRouter::new(router, actor)
    });
    tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    vlie_lsp_tests::wire::Wire::over(client_io)
}

#[tokio::test]
async fn will_create_and_did_create_seed_skeletons_skip_scripts_and_guard_duplicates() {
    // 1. Client without `applyEdit` and with `resourceOperations: ["create"]`:
    //    `willCreateFiles` returns `CreateFile` + text edits for Java & Kotlin, skips `.kts`
    //    and non-empty files, and `FileOpsGuard` prevents duplicate re-entrant seeding.
    let dir = tempfile::tempdir().unwrap();
    let acme = dir.path().join("com/acme");
    std::fs::create_dir_all(&acme).unwrap();
    let non_empty = acme.join("Existing.java");
    std::fs::write(&non_empty, "// already populated\n").unwrap();

    let mut will_wire = serve_file_ops(
        dir.path(),
        Vec::new(),
        json!({
            "workspace": {
                "workspaceEdit": {
                    "documentChanges": true,
                    "resourceOperations": ["create"]
                }
            }
        }),
    );
    let java_new = uri::from_path(&acme.join("Widget.java")).0;
    let kt_new = uri::from_path(&acme.join("Helper.kt")).0;
    let kts_new = uri::from_path(&acme.join("build.kts")).0;
    let existing_uri = uri::from_path(&non_empty).0;

    let create_params = json!({
        "files": [
            {"uri": java_new},
            {"uri": kt_new},
            {"uri": kts_new},
            {"uri": existing_uri},
        ]
    });
    will_wire
        .send_request(1, "workspace/willCreateFiles", create_params.clone())
        .await;
    let first_will = will_wire.response(1).await;
    let changes = first_will["result"]["documentChanges"].as_array().unwrap();
    // 2 seeded files * (`create` op + `TextDocumentEdit`) = 4 entries; `.kts` and non-empty
    // files are skipped.
    assert_eq!(changes.len(), 4, "{first_will}");
    let edit_dump = first_will["result"].to_string();
    assert!(
        edit_dump.contains("package com.acme;\\n\\npublic class Widget"),
        "{first_will}"
    );
    assert!(edit_dump.contains("package com.acme\\n"), "{first_will}");
    assert!(!edit_dump.contains("build.kts"), "{first_will}");
    assert!(!edit_dump.contains("Existing.java"), "{first_will}");

    // While `willCreateFiles` guard is active, a second `willCreateFiles` for the same paths
    // returns `null`.
    will_wire
        .send_request(2, "workspace/willCreateFiles", create_params)
        .await;
    assert!(will_wire.response(2).await["result"].is_null());

    // 2. Client with `workspace.applyEdit: true`: `willCreateFiles` returns `null`, and
    //    `didCreateFiles` seeds empty Java & Kotlin files on disk via `workspace/applyEdit`,
    //    skipping `.kts` and non-empty files and deduplicating in-flight requests until
    //    `SeedFinished` (or `didDeleteFiles`).
    let dir2 = tempfile::tempdir().unwrap();
    let acme2 = dir2.path().join("com/acme");
    std::fs::create_dir_all(&acme2).unwrap();
    let created_java = acme2.join("Created.java");
    let created_kt = acme2.join("Created.kt");
    let created_kts = acme2.join("script.kts");
    let filled_java = acme2.join("Filled.java");
    std::fs::write(&created_java, "").unwrap();
    std::fs::write(&created_kt, "").unwrap();
    std::fs::write(&created_kts, "").unwrap();
    std::fs::write(&filled_java, "package com.acme;\nclass Filled {}\n").unwrap();

    let mut did_wire = serve_file_ops(
        dir2.path(),
        Vec::new(),
        json!({
            "workspace": {
                "applyEdit": true,
                "workspaceEdit": {"documentChanges": true}
            }
        }),
    );

    let batch = json!({
        "files": [
            {"uri": uri::from_path(&created_java).0},
            {"uri": uri::from_path(&created_kt).0},
            {"uri": uri::from_path(&created_kts).0},
            {"uri": uri::from_path(&filled_java).0},
        ]
    });
    did_wire
        .send_request(1, "workspace/willCreateFiles", batch.clone())
        .await;
    assert!(did_wire.response(1).await["result"].is_null());

    did_wire
        .notify("workspace/didCreateFiles", batch.clone())
        .await;
    // Wait for the server's `workspace/applyEdit` without answering yet.
    let apply_req = did_wire
        .until(|m| m.get("method") == Some(&json!("workspace/applyEdit")))
        .await;
    assert_eq!(apply_req["params"]["label"], "Initialize new file");
    let doc_changes = apply_req["params"]["edit"]["documentChanges"]
        .as_array()
        .unwrap();
    assert_eq!(doc_changes.len(), 2, "{apply_req}");
    let seeded_str = apply_req["params"]["edit"].to_string();
    assert!(seeded_str.contains("public class Created"), "{apply_req}");
    assert!(seeded_str.contains("package com.acme\\n"), "{apply_req}");

    // Duplicate `didCreateFiles` while the first `applyEdit` is still unanswered is suppressed
    // by `FileOpsGuard`, so a ping request answers right away with no second `applyEdit`.
    did_wire
        .notify("workspace/didCreateFiles", batch.clone())
        .await;
    did_wire
        .send_request(2, "workspace/willDeleteFiles", json!({"files": []}))
        .await;
    assert!(did_wire.response(2).await["result"].is_null());
    assert!(
        !did_wire
            .seen()
            .iter()
            .any(|m| m.get("method") == Some(&json!("workspace/applyEdit"))),
        "duplicate in-flight didCreateFiles must not emit a second applyEdit"
    );

    // Answer the first `applyEdit` so `SeedFinished` releases the guard, and also exercise
    // `willDeleteFiles` + `didDeleteFiles`.
    did_wire
        .send(json!({"jsonrpc": "2.0", "id": apply_req["id"], "result": {"applied": true}}))
        .await;
    did_wire
        .send_request(
            3,
            "workspace/willDeleteFiles",
            json!({"files": [{"uri": uri::from_path(&created_java).0}]}),
        )
        .await;
    assert!(did_wire.response(3).await["result"].is_null());
    std::fs::remove_file(&created_java).unwrap();
    did_wire
        .notify(
            "workspace/didDeleteFiles",
            json!({"files": [{"uri": uri::from_path(&created_java).0}]}),
        )
        .await;

    // Re-creating the empty Java file after deletion seeds it again cleanly.
    std::fs::write(&created_java, "").unwrap();
    did_wire
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": uri::from_path(&created_java).0}]}),
        )
        .await;
    let reseeded = did_wire
        .until(|m| m.get("method") == Some(&json!("workspace/applyEdit")))
        .await;
    assert!(reseeded["params"]["edit"].to_string().contains("Created"));
    did_wire
        .send(json!({"jsonrpc": "2.0", "id": reseeded["id"], "result": {"applied": true}}))
        .await;
}

#[tokio::test]
async fn will_rename_and_did_rename_rewrite_java_and_kotlin_classes_packages_and_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let acme = dir.path().join("com/acme");
    let app = dir.path().join("com/app");
    std::fs::create_dir_all(&acme).unwrap();
    std::fs::create_dir_all(&app).unwrap();

    let item_java = acme.join("OldItem.java");
    let util_kt = acme.join("Util.kt");
    let consumer_java = app.join("Consumer.java");
    std::fs::write(&item_java, "package com.acme;\npublic class OldItem {}\n").unwrap();
    std::fs::write(&util_kt, "package com.acme\nclass KtBox\n").unwrap();
    std::fs::write(
        &consumer_java,
        "package com.app;\nimport com.acme.OldItem;\npublic class Consumer { OldItem item; }\n",
    )
    .unwrap();

    let mut wire = serve_file_ops(
        dir.path(),
        vec![
            (
                "com/acme/OldItem.java",
                "package com.acme;\npublic class OldItem {}\n",
            ),
            ("com/acme/Util.kt", "package com.acme\nclass KtBox\n"),
            (
                "com/app/Consumer.java",
                "package com.app;\nimport com.acme.OldItem;\npublic class Consumer { OldItem item; }\n",
            ),
        ],
        json!({"workspace": {"workspaceEdit": {"documentChanges": true}}}),
    );

    // 1. Single Java class rename (`OldItem.java` -> `RenamedItem.java`) updates the class
    //    declaration and cross-file references.
    let renamed_java = acme.join("RenamedItem.java");
    wire.send_request(
        1,
        "workspace/willRenameFiles",
        json!({
            "files": [{
                "oldUri": uri::from_path(&item_java).0,
                "newUri": uri::from_path(&renamed_java).0,
            }]
        }),
    )
    .await;
    let class_rename = wire.response(1).await;
    let rename_dump = class_rename["result"].to_string();
    assert!(rename_dump.contains("RenamedItem"), "{class_rename}");

    // 2. Directory move (`com/acme` -> `com/moved`) updates both Java and Kotlin `package`
    //    headers and cross-package imports.
    let moved_dir = dir.path().join("com/moved");
    wire.send_request(
        2,
        "workspace/willRenameFiles",
        json!({
            "files": [{
                "oldUri": uri::from_path(&acme).0,
                "newUri": uri::from_path(&moved_dir).0,
            }]
        }),
    )
    .await;
    let dir_move = wire.response(2).await;
    let move_changes = dir_move["result"]["documentChanges"].as_array().unwrap();
    assert_eq!(move_changes.len(), 3, "{dir_move}");
    let dir_dump = dir_move["result"].to_string();
    assert!(dir_dump.contains("\"newText\":\"com.moved\""), "{dir_move}");
    assert!(dir_dump.contains("import com.moved.OldItem;"), "{dir_move}");

    // 3. Perform the move on disk, send `didRenameFiles`, and verify workspace state settles.
    std::fs::rename(&acme, &moved_dir).unwrap();
    wire.notify(
        "workspace/didRenameFiles",
        json!({
            "files": [{
                "oldUri": uri::from_path(&acme).0,
                "newUri": uri::from_path(&moved_dir).0,
            }]
        }),
    )
    .await;
    wire.send_request(
        3,
        "vlie/syntaxTree",
        json!({"textDocument": {"uri": uri::from_path(&moved_dir.join("Util.kt")).0}}),
    )
    .await;
    let moved_cst = wire.response(3).await;
    assert!(
        moved_cst["result"]
            .as_str()
            .is_some_and(|s| s.contains("KtBox")),
        "{moved_cst}"
    );
}
