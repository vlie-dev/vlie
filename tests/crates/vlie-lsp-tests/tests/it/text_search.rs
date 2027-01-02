// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_lsp::text_search::{ScopeParam, TextSearchParams};
use vlie_lsp::uri;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry};

#[test]
fn a_scope_parses_from_its_wire_spelling() {
    let parse =
        |value: serde_json::Value| -> TextSearchParams { serde_json::from_value(value).unwrap() };
    let plain = parse(serde_json::json!({"pattern": "a"}));
    assert_eq!(plain.scope, ScopeParam::Workspace);
    assert_eq!(plain.limit, None);
    let deps = parse(serde_json::json!({"pattern": "a", "scope": "workspaceAndDeps"}));
    assert_eq!(deps.scope, ScopeParam::WorkspaceAndDeps);
    let root = parse(serde_json::json!({
        "pattern": "a", "scope": {"sourceRoot": "file:///w/src"}, "limit": 3
    }));
    assert_eq!(
        root.scope.to_scope(),
        Some(vlie_ide_symbol_queries::SearchScope::SourceRoot(
            "/w/src".into()
        ))
    );
    assert_eq!(root.limit, Some(3));
}

fn req(method: &str, params: Value) -> AnyRequest {
    let mut body = serde_json::Map::new();
    body.insert("id".into(), Value::from(1));
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn note(method: &str, params: Value) -> AnyNotification {
    let mut body = serde_json::Map::new();
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn build_jar_with_sources(dir: &Path) -> JarEntry {
    let jar_path = dir.join("dep.jar");
    let mut jar_zip = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
    jar_zip
        .start_file("p/Dep.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
    for (idx, text) in [(2u16, "p/Dep"), (4, "java/lang/Object")] {
        bytes.push(7);
        bytes.extend_from_slice(&idx.to_be_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&u16::try_from(text.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    for word in [0x21u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    jar_zip.write_all(&bytes).unwrap();
    jar_zip.finish().unwrap();

    let src_path = dir.join("dep-sources.jar");
    let mut src_zip = zip::ZipWriter::new(std::fs::File::create(&src_path).unwrap());
    src_zip
        .start_file("p/Dep.java", zip::write::SimpleFileOptions::default())
        .unwrap();
    src_zip
        .write_all(b"package p;\npublic class Dep {\n    int archiveOnlyNeedle = 7;\n}\n")
        .unwrap();
    src_zip.finish().unwrap();

    let digest = vlie_runtime::hash_archive(&jar_path).unwrap();
    JarEntry::new(jar_path, *digest.as_bytes())
}

#[tokio::test]
async fn text_search_covers_case_regex_limits_scopes_and_errors_across_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mod_a = root.join("mod_a");
    let mod_b = root.join("mod_b");
    let java_path = mod_a.join("Alpha.java");
    let kt_path = mod_b.join("Beta.kt");
    let jar = build_jar_with_sources(&root);
    let lib_uri = uri::library(&format!("{}/p/Dep.java", document_archive(&jar)));

    let client = vlie_lsp_tests::state::closed_client();
    client
        .filter()
        .set_client(json!({"workspace": {"textDocumentContent": {}}}));
    let mut router = vlie_lsp::router(client);
    {
        let state = router.state_mut();
        vlie_lsp_tests::state::seed_in_memory_workspace(
            state,
            &root,
            &[
                (
                    "mod_a/Alpha.java",
                    "class Alpha {\n    String a = \"NeedleTag_10\";\n    String b = \"needletag_20\";\n}\n",
                ),
                (
                    "mod_b/Beta.kt",
                    "class Beta {\n    val c = \"NEEDLETAG_30\"\n    val d = \"NeedleTag_40\"\n}\n",
                ),
            ],
            AvailabilityLevel::FullSemantic,
        );
        let cp = ClasspathInput::new(&state.workspace.db, vec![jar].into());
        state.workspace.db.set_classpath(cp);
    }

    let java_uri = uri::from_path(&java_path);
    let kt_uri = uri::from_path(&kt_path);

    // 1. Literal case-sensitive search finds exact-case matches in both Java and Kotlin.
    let exact = router
        .call(req("vlie/textSearch", json!({"pattern": "NeedleTag_"})))
        .await
        .unwrap();
    let exact_uris: Vec<&str> = exact
        .as_array()
        .unwrap()
        .iter()
        .map(|loc| loc["uri"].as_str().unwrap())
        .collect();
    assert_eq!(exact_uris.len(), 2);
    assert!(exact_uris.contains(&java_uri.0.as_str()) && exact_uris.contains(&kt_uri.0.as_str()));

    // 2. Case-insensitive regex matches all four occurrences across Java and Kotlin.
    let insensitive = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "(?i)needletag_[0-9]+"}),
        ))
        .await
        .unwrap();
    assert_eq!(insensitive.as_array().unwrap().len(), 4);

    // 3. Result `limit` truncates matches deterministically (including `limit: 0`).
    let capped = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "(?i)needletag_[0-9]+", "limit": 2}),
        ))
        .await
        .unwrap();
    assert_eq!(capped.as_array().unwrap().len(), 2);

    let zero = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "(?i)needletag_[0-9]+", "limit": 0}),
        ))
        .await
        .unwrap();
    assert_eq!(zero, json!([]));

    // 4. `sourceRoot` scope restricts matches to `mod_a` only, and `workspaceAndDeps`
    // includes attached library source archive matches under `vlie-lib:`.
    let scoped = router
        .call(req(
            "vlie/textSearch",
            json!({
                "pattern": "(?i)needletag_[0-9]+",
                "scope": {"sourceRoot": uri::from_path(&mod_a)},
            }),
        ))
        .await
        .unwrap();
    let scoped_list = scoped.as_array().unwrap();
    assert_eq!(scoped_list.len(), 2);
    assert!(scoped_list.iter().all(|loc| loc["uri"] == json!(java_uri)));

    let ws_only = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "archiveOnlyNeedle", "scope": "workspace"}),
        ))
        .await
        .unwrap();
    assert_eq!(ws_only, json!([]));

    let with_deps = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "archiveOnlyNeedle", "scope": "workspaceAndDeps"}),
        ))
        .await
        .unwrap();
    assert_eq!(with_deps[0]["uri"], json!(lib_uri));

    // 5. Invalid regex syntax and non-file `sourceRoot` URIs fail with INVALID_PARAMS.
    for bad_params in [
        json!({"pattern": "(unclosed["}),
        json!({"pattern": "Alpha", "scope": {"sourceRoot": "vlie-lib:///a/B.java"}}),
        json!({"pattern": "Alpha", "scope": {"sourceRoot": "https://example.com/src"}}),
    ] {
        let err = router
            .call(req("vlie/textSearch", bad_params.clone()))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS, "{bad_params}");
    }
}

#[tokio::test]
async fn unsaved_editor_overlay_takes_precedence_over_disk_text_until_closed() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("ws");
    let sibling = base.join("sibling");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    let kt_path = root.join("Live.kt");
    let disk_text = "class Live {\n    val marker = \"diskVersionToken\"\n}\n";
    std::fs::write(&kt_path, disk_text).unwrap();

    let mut router = vlie_lsp::router(vlie_lsp_tests::state::closed_client());
    {
        let state = router.state_mut();
        vlie_lsp_tests::state::seed_in_memory_workspace(
            state,
            &root,
            &[("Live.kt", disk_text)],
            AvailabilityLevel::FullSemantic,
        );
    }
    let kt_uri = uri::from_path(&kt_path);

    // Before opening, search sees the disk text.
    let on_disk = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "diskVersionToken"}),
        ))
        .await
        .unwrap();
    assert_eq!(on_disk.as_array().unwrap().len(), 1);

    // Opening and editing in memory shadows the disk file without writing to disk.
    let _ = router.notify(note(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": kt_uri,
                "languageId": "kotlin",
                "version": 1,
                "text": "class Live {\n    val marker = \"overlayUnsavedToken\"\n}\n",
            }
        }),
    ));
    let stale_disk = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "diskVersionToken"}),
        ))
        .await
        .unwrap();
    assert_eq!(stale_disk, json!([]));

    let live_overlay = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "overlayUnsavedToken"}),
        ))
        .await
        .unwrap();
    assert_eq!(live_overlay.as_array().unwrap().len(), 1);
    assert_eq!(live_overlay[0]["uri"], json!(kt_uri));

    // Closing the unsaved buffer reverts the workspace to the disk text.
    let _ = router.notify(note(
        "textDocument/didClose",
        json!({"textDocument": {"uri": kt_uri}}),
    ));
    let restored = router
        .call(req(
            "vlie/textSearch",
            json!({"pattern": "diskVersionToken"}),
        ))
        .await
        .unwrap();
    assert_eq!(restored.as_array().unwrap().len(), 1);

    // An unsaved overlay in a not-yet-created subdirectory is still matched when
    // `sourceRoot` points through a symlinked workspace alias to that missing directory.
    #[cfg(unix)]
    {
        let alias_holder = tempfile::tempdir().unwrap();
        let sym_root = alias_holder.path().join("linked_ws");
        std::os::unix::fs::symlink(&root, &sym_root).unwrap();
        let unsaved_leaf = root.join("generated").join("Draft.java");
        let unsaved_uri = uri::from_path(&unsaved_leaf);
        let draft_text = "class Draft { String s = \"symlinkMissingLeafNeedle\"; }\n";
        vlie_lsp_tests::state::register_in_memory_file(
            router.state_mut(),
            &unsaved_leaf,
            draft_text,
        );
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": unsaved_uri,
                    "languageId": "java",
                    "version": 1,
                    "text": draft_text,
                }
            }),
        ));
        let via_symlink = router
            .call(req(
                "vlie/textSearch",
                json!({
                    "pattern": "symlinkMissingLeafNeedle",
                    "scope": {"sourceRoot": uri::from_path(&sym_root.join("generated"))},
                }),
            ))
            .await
            .unwrap();
        let list = via_symlink.as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["uri"], json!(unsaved_uri));

        // Left-to-right symlink resolution: `linked_ws/../sibling/missing_gen`
        // must follow `linked_ws -> base/ws` before folding `..` to `base/sibling`,
        // not lexically fold to `alias_holder/sibling`.
        let sibling_draft = sibling.join("missing_gen").join("Peer.java");
        let sibling_uri = uri::from_path(&sibling_draft);
        let peer_text = "class Peer { String s = \"symlinkParentDotDotNeedle\"; }\n";
        vlie_lsp_tests::state::register_in_memory_file(
            router.state_mut(),
            &sibling_draft,
            peer_text,
        );
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": sibling_uri,
                    "languageId": "java",
                    "version": 1,
                    "text": peer_text,
                }
            }),
        ));
        let dotdot_uri = format!("{}/../sibling/missing_gen", uri::from_path(&sym_root).0);
        let via_dotdot = router
            .call(req(
                "vlie/textSearch",
                json!({
                    "pattern": "symlinkParentDotDotNeedle",
                    "scope": {"sourceRoot": dotdot_uri},
                }),
            ))
            .await
            .unwrap();
        let dotdot_list = via_dotdot.as_array().unwrap();
        assert_eq!(dotdot_list.len(), 1, "{via_dotdot}");
        assert_eq!(dotdot_list[0]["uri"], json!(sibling_uri));
    }
}
