// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The refresh of the library documents the client shows.

use std::path::Path;

use serde_json::{Value, json};
use vlie_lsp_delivery::refresh::{ask_to_refetch_library, changed_library_documents};
use vlie_lsp_editor_state::library_documents::{Served, text_hash};
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::lsp::Wire;

use crate::support::sent;

/// REQ-9875: a served document whose text the classpath now gives
/// differently is found changed, and one served as it
/// is now isn't. A machine without a JDK has no class to serve.
#[test]
fn a_served_document_with_new_text_is_changed() {
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        assert!(std::env::var_os("CI").is_none(), "CI must provide a JDK");
        return;
    };
    let mut db = VlieDatabase::new();
    let entry = vlie_salsa::JarEntry::new(image, [9u8; 16]);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
    let classpath = vlie_salsa::ClasspathInput::new(&db, jars);
    db.set_classpath(classpath);
    let path = format!("/{}/java/lang/String.java", "09".repeat(16));
    let now = vlie_ide_declaration_rendering::library::library_document_at(&db, &path).unwrap();
    let hash = text_hash(&now.text);
    assert!(changed_library_documents(&db, &[(path.clone(), hash)]).is_empty());
    // The text a stub had before a source archive replaced it.
    assert_eq!(
        changed_library_documents(&db, &[(path.clone(), hash ^ 1)]),
        [path]
    );
    let gone = format!("/{}/java/lang/NoSuchClass.java", "09".repeat(16));
    assert!(changed_library_documents(&db, &[(gone, 0)]).is_empty());
}

/// The client still shows `paths`.
fn served(paths: &[&str]) -> Served {
    let mut served = Served::default();
    for (path, hash) in paths.iter().zip(1..) {
        served.serve((*path).to_owned(), hash);
    }
    served
}

/// REQ-9875: the client is asked for each changed document by the URI it
/// shows it under, one at a time and in order. A document it closed while
/// the text was compared isn't asked for, and a refusal of one doesn't keep
/// the next from being asked for.
#[tokio::test]
async fn each_changed_document_is_asked_for_in_turn() {
    let (client, mut wire) = Wire::capture();
    let served = served(&["/0a/p/First.java", "/0a/p/Same.java", "/0a/p/Second.java"]);
    let changed = ["/0a/p/First.java", "/0a/p/Closed.java", "/0a/p/Second.java"];
    ask_to_refetch_library(&client, &served, changed.map(str::to_owned).into());
    for path in ["/0a/p/First.java", "/0a/p/Second.java"] {
        let asked = wire.next().await;
        assert_eq!(asked["method"], "workspace/textDocumentContent/refresh");
        let uri = vlie_lsp_protocol::uri::library(path);
        assert_eq!(asked["params"], json!({"uri": uri}));
        assert_eq!(sent(&client, &mut wire).await, [Value::Null; 0], "{path}");
        let refusal = json!({"code": -32603, "message": "can't show it"});
        wire.send(json!({"jsonrpc": "2.0", "id": asked["id"], "error": refusal}))
            .await;
    }
    assert_eq!(sent(&client, &mut wire).await, [Value::Null; 0]);
}

/// Nothing changed that the client shows, so it is asked for nothing.
#[tokio::test]
async fn closed_documents_are_not_asked_for() {
    let (client, mut wire) = Wire::capture();
    for (shown, changed) in [
        (vec!["/0a/p/A.java"], vec![]),
        (vec![], vec!["/0a/p/A.java"]),
    ] {
        let changed = changed.into_iter().map(str::to_owned).collect();
        ask_to_refetch_library(&client, &served(&shown), changed);
    }
    tokio::task::yield_now().await;
    assert_eq!(sent(&client, &mut wire).await, [Value::Null; 0]);
}
