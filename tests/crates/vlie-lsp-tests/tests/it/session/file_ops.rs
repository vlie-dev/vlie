// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end LSP file-operation and aliased-URI tests covering symlinked
//! Unix workspaces and Windows short/ordinary paths with both drive-letter
//! cases.

use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{session_on, start};

/// Write a small Java + Kotlin project with `.vlie/project.json` under `root`.
fn seed_workspace(root: &Path, absolute_source_roots: bool) {
    let java_dir = root
        .join("src")
        .join("main")
        .join("java")
        .join("com")
        .join("acme");
    let kt_dir = root
        .join("src")
        .join("main")
        .join("kotlin")
        .join("com")
        .join("acme");
    std::fs::create_dir_all(java_dir.join("sub")).unwrap();
    std::fs::create_dir_all(kt_dir.join("sub")).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();

    let (java_root, kt_root) = if absolute_source_roots {
        (
            root.join("src")
                .join("main")
                .join("java")
                .to_string_lossy()
                .into_owned(),
            root.join("src")
                .join("main")
                .join("kotlin")
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        ("src/main/java".to_owned(), "src/main/kotlin".to_owned())
    };
    std::fs::write(
        root.join(".vlie").join("project.json"),
        json!({
            "version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
                "id": "app",
                "source_roots": [
                    {"path": java_root, "kind": "main", "language": "java"},
                    {"path": kt_root, "kind": "main", "language": "kotlin"}
                ],
                "compiler": {"java_release": 17}
            }],
            "working_set": ["app"]
        })
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        java_dir.join("Existing.java"),
        "package com.acme;\n\npublic class Existing {\n    public void use() {\n        RenameMe r = new RenameMe();\n    }\n}\n",
    )
    .unwrap();
    std::fs::write(
        java_dir.join("RenameMe.java"),
        "package com.acme;\n\npublic class RenameMe {\n}\n",
    )
    .unwrap();
    std::fs::write(
        java_dir.join("MoveMe.java"),
        "package com.acme;\n\npublic class MoveMe {\n}\n",
    )
    .unwrap();
    std::fs::write(
        java_dir.join("UseMoved.java"),
        "package com.acme;\n\npublic class UseMoved {\n    MoveMe m;\n}\n",
    )
    .unwrap();
    std::fs::write(
        kt_dir.join("KtRenameMe.kt"),
        "package com.acme\n\nclass KtRenameMe\n",
    )
    .unwrap();
    std::fs::write(
        kt_dir.join("KtUseRename.kt"),
        "package com.acme\n\nfun useKt(): KtRenameMe = KtRenameMe()\n",
    )
    .unwrap();
    std::fs::write(
        kt_dir.join("KtMoveMe.kt"),
        "package com.acme\n\nclass KtMoveMe\n",
    )
    .unwrap();
    std::fs::write(
        kt_dir.join("KtUseMoved.kt"),
        "package com.acme\n\nfun useMovedKt(): KtMoveMe = KtMoveMe()\n",
    )
    .unwrap();
}

/// Convert an LSP UTF-16 `(line, character)` position to a byte offset in `text`.
fn utf16_offset(text: &str, line: u32, character: u32) -> usize {
    let mut byte_offset = 0usize;
    for (current_line, segment) in text.split_inclusive('\n').enumerate() {
        if current_line == line as usize {
            let mut units = 0u32;
            for (idx, ch) in segment.char_indices() {
                if units == character {
                    return byte_offset + idx;
                }
                units += ch.len_utf16() as u32;
            }
            return byte_offset + segment.len();
        }
        byte_offset += segment.len();
    }
    text.len()
}

/// Apply every `TextDocumentEdit` in a `WorkspaceEdit` to disk, checking that
/// no resource operations appear and every URI starts with `required_prefix`.
/// Returns the list of edited URIs.
fn apply_workspace_edit_to_disk(label: &str, edit: &Value, required_prefix: &str) -> Vec<String> {
    let changes = edit["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("{label}: expected documentChanges in {edit}"));
    assert!(
        !changes.is_empty(),
        "{label}: empty documentChanges in {edit}"
    );
    let mut uris = Vec::with_capacity(changes.len());
    for change in changes {
        assert!(
            change.get("kind").is_none(),
            "{label}: file-operation edit must not include resource operations: {edit}"
        );
        let uri_str = change["textDocument"]["uri"]
            .as_str()
            .unwrap_or_else(|| panic!("{label}: missing textDocument.uri in {change}"));
        assert!(
            uri_str.starts_with(required_prefix),
            "{label}: edit URI {uri_str} did not preserve client prefix {required_prefix}"
        );
        let path = vlie_lsp::uri::to_path(&gen_lsp_types::Uri(uri_str.to_owned()))
            .unwrap_or_else(|| panic!("{label}: invalid edit URI {uri_str}"));
        let mut content = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{label}: failed to read {}: {e}", path.display()));
        let mut raw_edits: Vec<(usize, usize, &str)> = change["edits"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: missing edits in {change}"))
            .iter()
            .map(|e| {
                let start = utf16_offset(
                    &content,
                    e["range"]["start"]["line"].as_u64().unwrap() as u32,
                    e["range"]["start"]["character"].as_u64().unwrap() as u32,
                );
                let end = utf16_offset(
                    &content,
                    e["range"]["end"]["line"].as_u64().unwrap() as u32,
                    e["range"]["end"]["character"].as_u64().unwrap() as u32,
                );
                (start, end, e["newText"].as_str().unwrap())
            })
            .collect();
        raw_edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        for (start, end, new_text) in raw_edits {
            content.replace_range(start..end, new_text);
        }
        std::fs::write(&path, content)
            .unwrap_or_else(|e| panic!("{label}: failed to write {}: {e}", path.display()));
        uris.push(uri_str.to_owned());
    }
    uris
}

/// Exercise real create, rename, and move file operations through a live LSP
/// session whose workspace folder is spelled `client_root_uri` (with expected
/// outgoing URI prefix `expected_root_prefix`), applying every returned edit
/// and performing every rename/move on disk before verifying resulting files.
async fn assert_file_ops(
    label: &str,
    disk_root: &Path,
    client_root_uri: &str,
    expected_root_prefix: &str,
) {
    let join_client = |rel: &str| format!("{client_root_uri}/{rel}");
    let join_expected = |rel: &str| format!("{expected_root_prefix}/{rel}");
    let disk = |rel: &str| {
        let mut path = disk_root.to_path_buf();
        for part in rel.split('/') {
            path.push(part);
        }
        path
    };

    let (mut client, handle) = start();
    client
        .answers
        .push(("workspace/applyEdit".to_owned(), json!({"applied": true})));
    let capabilities = json!({
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    });
    let init = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": client_root_uri,
                "workspaceFolders": [{"uri": client_root_uri, "name": "workspace"}],
                "capabilities": capabilities
            }),
        )
        .await;
    assert!(init.get("error").is_none(), "{label}: {init}");
    client.notify("initialized", json!({})).await;

    // 1. Create empty Java and Kotlin files, apply starting-text edits, and check disk contents.
    let created_java = disk("src/main/java/com/acme/Created.java");
    let created_kt = disk("src/main/kotlin/com/acme/KtCreated.kt");
    std::fs::write(&created_java, "").unwrap();
    std::fs::write(&created_kt, "").unwrap();
    let created_java_uri = join_client("src/main/java/com/acme/Created.java");
    let created_kt_uri = join_client("src/main/kotlin/com/acme/KtCreated.kt");
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": created_java_uri}, {"uri": created_kt_uri}]}),
        )
        .await;
    let applied = client.server_request("workspace/applyEdit").await;
    let create_uris =
        apply_workspace_edit_to_disk(label, &applied["params"]["edit"], client_root_uri);
    assert_eq!(
        create_uris,
        vec![created_java_uri, created_kt_uri],
        "{label}"
    );
    assert_eq!(
        std::fs::read_to_string(&created_java).unwrap(),
        "package com.acme;\n\npublic class Created {\n}\n",
        "{label}: Created.java"
    );
    assert_eq!(
        std::fs::read_to_string(&created_kt).unwrap(),
        "package com.acme\n",
        "{label}: KtCreated.kt"
    );

    // 2. Rename Java file: apply returned edit, rename on disk, notify didRenameFiles, verify contents.
    let old_java = join_client("src/main/java/com/acme/RenameMe.java");
    let new_java = join_client("src/main/java/com/acme/Renamed.java");
    let java_rename = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_java, "newUri": new_java}]}),
        )
        .await;
    let uris = apply_workspace_edit_to_disk(label, &java_rename["result"], expected_root_prefix);
    assert!(
        uris.contains(&join_expected("src/main/java/com/acme/RenameMe.java")),
        "{label}: {uris:?}"
    );
    assert!(
        uris.contains(&join_expected("src/main/java/com/acme/Existing.java")),
        "{label}: {uris:?}"
    );
    std::fs::rename(
        disk("src/main/java/com/acme/RenameMe.java"),
        disk("src/main/java/com/acme/Renamed.java"),
    )
    .unwrap();
    client
        .notify(
            "workspace/didRenameFiles",
            json!({"files": [{"oldUri": old_java, "newUri": new_java}]}),
        )
        .await;
    let renamed_java_text =
        std::fs::read_to_string(disk("src/main/java/com/acme/Renamed.java")).unwrap();
    assert!(
        renamed_java_text.contains("public class Renamed"),
        "{label}: unexpected Renamed.java:\n{renamed_java_text}"
    );
    let existing_java_text =
        std::fs::read_to_string(disk("src/main/java/com/acme/Existing.java")).unwrap();
    assert!(
        existing_java_text.contains("Renamed r = new Renamed();"),
        "{label}: unexpected Existing.java:\n{existing_java_text}"
    );

    // 3. Move Java file: apply returned edit, move on disk, notify didRenameFiles, verify contents.
    let old_move_java = join_client("src/main/java/com/acme/MoveMe.java");
    let new_move_java = join_client("src/main/java/com/acme/sub/MoveMe.java");
    let java_move = client
        .request(
            3,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_move_java, "newUri": new_move_java}]}),
        )
        .await;
    let uris = apply_workspace_edit_to_disk(label, &java_move["result"], expected_root_prefix);
    assert!(
        uris.contains(&join_expected("src/main/java/com/acme/MoveMe.java")),
        "{label}: {uris:?}"
    );
    assert!(
        uris.contains(&join_expected("src/main/java/com/acme/UseMoved.java")),
        "{label}: {uris:?}"
    );
    std::fs::rename(
        disk("src/main/java/com/acme/MoveMe.java"),
        disk("src/main/java/com/acme/sub/MoveMe.java"),
    )
    .unwrap();
    client
        .notify(
            "workspace/didRenameFiles",
            json!({"files": [{"oldUri": old_move_java, "newUri": new_move_java}]}),
        )
        .await;
    let moved_java_text =
        std::fs::read_to_string(disk("src/main/java/com/acme/sub/MoveMe.java")).unwrap();
    assert!(
        moved_java_text.contains("package com.acme.sub;"),
        "{label}: unexpected sub/MoveMe.java:\n{moved_java_text}"
    );
    let use_moved_java_text =
        std::fs::read_to_string(disk("src/main/java/com/acme/UseMoved.java")).unwrap();
    assert!(
        use_moved_java_text.contains("import com.acme.sub.MoveMe;"),
        "{label}: unexpected UseMoved.java:\n{use_moved_java_text}"
    );

    // 4. Rename Kotlin file: apply returned edit, rename on disk, notify didRenameFiles, verify contents.
    let old_kt = join_client("src/main/kotlin/com/acme/KtRenameMe.kt");
    let new_kt = join_client("src/main/kotlin/com/acme/KtRenamed.kt");
    let kt_rename = client
        .request(
            4,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_kt, "newUri": new_kt}]}),
        )
        .await;
    let uris = apply_workspace_edit_to_disk(label, &kt_rename["result"], expected_root_prefix);
    assert!(
        uris.contains(&join_expected("src/main/kotlin/com/acme/KtRenameMe.kt")),
        "{label}: {uris:?}"
    );
    assert!(
        uris.contains(&join_expected("src/main/kotlin/com/acme/KtUseRename.kt")),
        "{label}: {uris:?}"
    );
    std::fs::rename(
        disk("src/main/kotlin/com/acme/KtRenameMe.kt"),
        disk("src/main/kotlin/com/acme/KtRenamed.kt"),
    )
    .unwrap();
    client
        .notify(
            "workspace/didRenameFiles",
            json!({"files": [{"oldUri": old_kt, "newUri": new_kt}]}),
        )
        .await;
    let renamed_kt_text =
        std::fs::read_to_string(disk("src/main/kotlin/com/acme/KtRenamed.kt")).unwrap();
    assert!(
        renamed_kt_text.contains("class KtRenamed"),
        "{label}: unexpected KtRenamed.kt:\n{renamed_kt_text}"
    );
    let use_kt_text =
        std::fs::read_to_string(disk("src/main/kotlin/com/acme/KtUseRename.kt")).unwrap();
    assert!(
        use_kt_text.contains("KtRenamed"),
        "{label}: unexpected KtUseRename.kt:\n{use_kt_text}"
    );

    // 5. Move Kotlin file: apply returned edit, move on disk, notify didRenameFiles, verify contents.
    let old_move_kt = join_client("src/main/kotlin/com/acme/KtMoveMe.kt");
    let new_move_kt = join_client("src/main/kotlin/com/acme/sub/KtMoveMe.kt");
    let kt_move = client
        .request(
            5,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_move_kt, "newUri": new_move_kt}]}),
        )
        .await;
    let uris = apply_workspace_edit_to_disk(label, &kt_move["result"], expected_root_prefix);
    assert!(
        uris.contains(&join_expected("src/main/kotlin/com/acme/KtMoveMe.kt")),
        "{label}: {uris:?}"
    );
    assert!(
        uris.contains(&join_expected("src/main/kotlin/com/acme/KtUseMoved.kt")),
        "{label}: {uris:?}"
    );
    std::fs::rename(
        disk("src/main/kotlin/com/acme/KtMoveMe.kt"),
        disk("src/main/kotlin/com/acme/sub/KtMoveMe.kt"),
    )
    .unwrap();
    client
        .notify(
            "workspace/didRenameFiles",
            json!({"files": [{"oldUri": old_move_kt, "newUri": new_move_kt}]}),
        )
        .await;
    let moved_kt_text =
        std::fs::read_to_string(disk("src/main/kotlin/com/acme/sub/KtMoveMe.kt")).unwrap();
    assert!(
        moved_kt_text.contains("package com.acme.sub"),
        "{label}: unexpected sub/KtMoveMe.kt:\n{moved_kt_text}"
    );
    let use_moved_kt_text =
        std::fs::read_to_string(disk("src/main/kotlin/com/acme/KtUseMoved.kt")).unwrap();
    assert!(
        use_moved_kt_text.contains("import com.acme.sub.KtMoveMe"),
        "{label}: unexpected KtUseMoved.kt:\n{use_moved_kt_text}"
    );

    let shutdown = client.request(99, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{label}: {shutdown}");
    client.notify("exit", Value::Null).await;
    assert_eq!(handle.await.unwrap(), 0, "{label}");
}

/// REQ-9865, REQ-9866, REQ-9867: file creation, rename, and move under a
/// symlinked workspace folder return edits targeting the client's symlinked
/// URIs rather than canonical paths and produce the expected files on disk.
#[cfg(unix)]
#[tokio::test]
async fn file_ops_under_symlinked_workspace_preserve_client_uris() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let link = dir.path().join("alias");
    seed_workspace(&real, false);
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let uri = vlie_lsp::uri::from_path(&link).0;
    assert_file_ops("unix-symlink", &real, &uri, &uri).await;
}

/// SPC-0266: diagnostic `relatedInformation` locations map back under the
/// client's aliased workspace root via `UriMapper` rather than leaking the
/// server's canonical filesystem path.
#[tokio::test]
async fn diagnostic_related_information_uses_client_aliased_uris() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let pkg = real
        .join("src")
        .join("main")
        .join("java")
        .join("com")
        .join("acme");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("Base.java"),
        "package com.acme;\n\npublic class Base {\n    public final void f() {}\n}\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("Sub.java"),
        "package com.acme;\n\npublic class Sub extends Base {\n    public void f() {}\n}\n",
    )
    .unwrap();

    #[cfg(unix)]
    let (client_root_uri, expected_prefix) = {
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let uri = vlie_lsp::uri::from_path(&link).0;
        (uri.clone(), uri)
    };
    #[cfg(windows)]
    let (client_root_uri, expected_prefix) = {
        let canonical = real.canonicalize().unwrap();
        let text = canonical.to_string_lossy();
        let ordinary = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
        windows_drive_uris(&ordinary, false, true)
    };

    let (mut client, handle) = start();
    let capabilities = json!({
        "textDocument": {
            "diagnostic": {
                "relatedInformation": true
            }
        }
    });
    let init = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": client_root_uri,
                "workspaceFolders": [{"uri": client_root_uri, "name": "workspace"}],
                "capabilities": capabilities
            }),
        )
        .await;
    assert!(init.get("error").is_none(), "{init}");
    client.notify("initialized", json!({})).await;

    let sub_uri = format!("{client_root_uri}/src/main/java/com/acme/Sub.java");
    let report = client
        .request(
            2,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": sub_uri}}),
        )
        .await;
    let items = report["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("expected diagnostic items in {report}"));
    let related_uris: Vec<&str> = items
        .iter()
        .filter_map(|item| item["relatedInformation"].as_array())
        .flatten()
        .filter_map(|info| info["location"]["uri"].as_str())
        .collect();
    let expected_base = format!("{expected_prefix}/src/main/java/com/acme/Base.java");
    assert!(
        related_uris.contains(&expected_base.as_str()),
        "expected relatedInformation URI {expected_base} in {report}"
    );

    let shutdown = client.request(99, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    client.notify("exit", Value::Null).await;
    assert_eq!(handle.await.unwrap(), 0);
}

#[cfg(windows)]
fn windows_short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::process::CommandExt as _;

    let output = std::process::Command::new("cmd")
        .raw_arg(format!(
            r#"/C for %I in ("{}") do @echo %~sI"#,
            path.display()
        ))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// Return a verified genuine Windows 8.3 short-path alias of `ordinary`
/// (containing `~`, lexically distinct from `ordinary`, and canonicalizing to
/// the exact same workspace directory).
#[cfg(windows)]
fn genuine_short_alias(ordinary: &Path) -> Option<PathBuf> {
    let short = windows_short_path(ordinary)?;
    let short_str = short.to_string_lossy();
    if !short_str.contains('~') || short == ordinary {
        return None;
    }
    if short.canonicalize().ok()? != ordinary.canonicalize().ok()? {
        return None;
    }
    Some(short)
}

#[cfg(windows)]
fn windows_drive_uris(path: &Path, uppercase_drive: bool, encode_colon: bool) -> (String, String) {
    let raw = vlie_lsp::uri::from_path(path).0;
    let rest = raw
        .strip_prefix("file:///")
        .unwrap_or_else(|| panic!("expected file:/// URI, got {raw}"));
    let mut chars = rest.chars();
    let drive = chars.next().expect("drive letter");
    let after_drive = chars.as_str();
    let after_colon = after_drive
        .strip_prefix(':')
        .unwrap_or_else(|| panic!("expected drive colon in {raw}"));
    let drive = if uppercase_drive {
        drive.to_ascii_uppercase()
    } else {
        drive.to_ascii_lowercase()
    };
    let expected = format!("file:///{drive}:{after_colon}");
    let client = if encode_colon {
        format!("file:///{drive}%3A{after_colon}")
    } else {
        expected.clone()
    };
    (client, expected)
}

/// REQ-9865, REQ-9866, REQ-9867: on Windows, creating, renaming, and moving
/// Java and Kotlin files succeeds under both a genuine 8.3 short-name path and
/// an ordinary path, with either case of the drive letter.
#[cfg(windows)]
#[tokio::test]
async fn file_ops_work_under_short_and_ordinary_windows_paths_with_either_drive_case() {
    let dir = tempfile::tempdir().unwrap();
    let strip_verbatim = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };

    // Exercise ordinary long paths (with relative source roots in project.json)
    // and genuine 8.3 short paths (with both long and short absolute source
    // roots) under both uppercase and lowercase drive letters.
    let cases = [
        ("OrdinaryUpper", false, false, false, true, false),
        ("OrdinaryLower", false, false, false, false, true),
        ("ShortUpper", true, true, false, true, false),
        ("ShortLower", true, true, true, false, true),
    ];

    for (name, use_short, absolute_roots, roots_from_client_path, upper_drive, encode_colon) in
        cases
    {
        let workspace = dir.path().join(format!("LongWorkspace{name}"));
        std::fs::create_dir_all(&workspace).unwrap();
        let ordinary = strip_verbatim(&workspace.canonicalize().unwrap());
        let client_path = if use_short {
            match genuine_short_alias(&ordinary) {
                Some(short) => short,
                None if std::env::var_os("CI").is_some() => {
                    panic!(
                        "expected a genuine 8.3 short-path alias on Windows CI for {}",
                        ordinary.display()
                    );
                }
                None => {
                    eprintln!(
                        "MISSING COVERAGE ({name}): volume for {} has no 8.3 short-path aliases; skipping short-name case locally",
                        ordinary.display()
                    );
                    continue;
                }
            }
        } else {
            ordinary.clone()
        };
        let seed_root = if roots_from_client_path {
            &client_path
        } else {
            &ordinary
        };
        seed_workspace(seed_root, absolute_roots);
        let (client_uri, expected_prefix) =
            windows_drive_uris(&client_path, upper_drive, encode_colon);
        assert_file_ops(name, &ordinary, &client_uri, &expected_prefix).await;
    }
}

/// A move whose edit is refused answers no edit, since the editor moves the
/// file either way, and tells the user why its code wasn't updated.
#[tokio::test]
async fn a_refused_file_move_says_why() {
    let files = [
        ("p/A.java", "package p;\n\npublic class A {}\n"),
        ("q/A.java", "package q;\n\npublic class A {}\n"),
    ];
    let capabilities = json!({"window": {"showMessage": {}}});
    let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
    let answer = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": uris[0], "newUri": uris[1]}]}),
        )
        .await;
    assert_eq!(answer["result"], Value::Null, "{answer}");
    // The server shows other notices too, such as of an unsynced build.
    loop {
        let told = client.notification("window/showMessage").await;
        let message = told["params"]["message"].as_str().unwrap_or_default();
        if message.contains("`q.A` is already declared here") {
            assert!(message.starts_with("The move updated no code"), "{message}");
            break;
        }
    }
}

mod physical;
