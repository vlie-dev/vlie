// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Several content changes in one `didChange` (REQ-8019, REQ-8798).

use serde_json::{Value, json};

use super::{TestClient, in_restart_child, start, usages_collected};

/// A replacement of the first `needle` by the text after it.
type Replacement = (&'static str, &'static str);

/// The LSP content changes for `replacements`, each positioned in UTF-16
/// units against the text the earlier ones left, and the resulting text.
fn changes(text: &str, replacements: &[Replacement]) -> (Vec<Value>, String) {
    let mut text = text.to_owned();
    let changes = replacements
        .iter()
        .map(|&(needle, replacement)| {
            let start = text
                .find(needle)
                .unwrap_or_else(|| panic!("no {needle:?} in {text:?}"));
            let position = |offset: usize| {
                let line_start = text[..offset].rfind('\n').map_or(0, |n| n + 1);
                json!({
                    "line": text[..offset].matches('\n').count(),
                    "character": text[line_start..offset].encode_utf16().count(),
                })
            };
            let range = json!({"start": position(start), "end": position(start + needle.len())});
            text.replace_range(start..start + needle.len(), replacement);
            json!({"range": range, "text": replacement})
        })
        .collect();
    (changes, text)
}

/// How the parser takes a batch.
#[derive(Copy, Clone)]
enum Parse {
    /// It reparses one body.
    Body,
    /// It parses the whole file.
    Full,
}

struct Session {
    client: TestClient,
    id: i64,
}

impl Session {
    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let response = self.client.request(self.id, method, params).await;
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    async fn open(&mut self, uri: &str, language: &str, text: &str) {
        let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
        self.client
            .notify("textDocument/didOpen", json!({"textDocument": document}))
            .await;
    }

    async fn change(&mut self, uri: &str, version: i32, changes: Vec<Value>) {
        let params = json!({
            "textDocument": {"uri": uri, "version": version}, "contentChanges": changes
        });
        self.client.notify("textDocument/didChange", params).await;
    }

    async fn tree(&mut self, uri: &str) -> String {
        let params = json!({"textDocument": {"uri": uri}});
        let tree = self.request("vlie/syntaxTree", params).await;
        tree.as_str().expect("an open document").to_owned()
    }

    async fn parses(&mut self) -> (u64, u64) {
        let metrics = self.request("vlie/metrics", Value::Null).await;
        let count = |name: &str| metrics["workCounts"][name].as_u64().unwrap();
        (count("full_parses"), count("diet_parses"))
    }

    /// The version a workspace pull reports for the open `uri`.
    async fn version(&mut self, uri: &str) -> Value {
        self.id += 1;
        let params = json!({"previousResultIds": []});
        let (response, batches) = self
            .client
            .streamed(self.id, "workspace/diagnostic", params)
            .await;
        let mut items = batches
            .iter()
            .flat_map(|batch| batch["items"].as_array())
            .flatten();
        let item = items.find(|item| item["uri"] == uri);
        item.unwrap_or_else(|| panic!("no {uri} in {batches:?}: {response}"))["version"].clone()
    }
}

/// REQ-8019, REQ-8798, REQ-9883: two and three partial changes in one
/// notification, at UTF-16 positions past non-ASCII text, give the text of
/// the changes applied in order by reparsing one body. A whole-document
/// batch, a batch that changes nothing and a reopen replace the text.
#[tokio::test]
async fn several_changes_in_one_notification_reparse_one_body() {
    // Parser counters are process-wide.
    if !in_restart_child("several_changes_in_one_notification_reparse_one_body") {
        return;
    }
    // The unresolved `Missing` keeps each file in the workspace pull, which
    // leaves out a file with no diagnostics.
    let cases = [
        (
            "java",
            "java",
            "class A {\n  void f() {\n    String s = \"é😀\"; int x = 1;\n  }\n  void g() {}\n  Missing m;\n}\n",
        ),
        (
            "kotlin",
            "kt",
            "class A {\n  fun f() {\n    val s = \"é😀\"; var x = 1\n  }\n  fun g() {}\n  val m: Missing? = null\n}\n",
        ),
    ];
    for (language, extension, text) in cases {
        let workspace = tempfile::tempdir().unwrap();
        let sources = workspace.path().join("src");
        std::fs::create_dir(&sources).unwrap();
        let file = sources.join(format!("A.{extension}"));
        let fresh = sources.join(format!("B.{extension}"));
        std::fs::write(&file, text).unwrap();
        // A workspace pull, which reports each document's version, covers a
        // project model's sources.
        let model = json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".", "dependencies": [],
            "source_roots": [{"path": "src", "kind": "source", "language": language}]
        }]});
        std::fs::create_dir(workspace.path().join(".vlie")).unwrap();
        std::fs::write(
            workspace.path().join(".vlie/project.json"),
            model.to_string(),
        )
        .unwrap();
        let root = vlie_lsp::uri::from_path(workspace.path()).0;
        let uri = vlie_lsp::uri::from_path(&file).0;
        let fresh = vlie_lsp::uri::from_path(&fresh).0;
        let (client, server) = start();
        let mut session = Session { client, id: 0 };
        let params = json!({
            "processId": null, "rootUri": root, "trace": "messages",
            "capabilities": {"textDocument": {"diagnostic": {}}}
        });
        session.request("initialize", params).await;
        session.client.notify("initialized", json!({})).await;
        usages_collected(&mut session.client).await;
        session.open(&uri, language, text).await;
        session.tree(&uri).await;

        // Two changes, three whose later ones come earlier in the text, an
        // unchanged replacement outside the body with a change inside it, and
        // changes in two bodies, which no one body covers.
        let batches: [(&[Replacement], Parse); 4] = [
            (&[("x = 1", "x = 10"), ("10", "10 + 2")], Parse::Body),
            (
                &[("10 + 2", "3"), ("x =", "count ="), ("é😀", "😀é😀")],
                Parse::Body,
            ),
            (&[("class A", "class A"), ("= 3", "= 4")], Parse::Body),
            (&[("= 4", "= 5"), ("g() {}", "g() { f() }")], Parse::Full),
        ];
        let mut current = text.to_owned();
        let mut version = 1;
        for (batch, parse) in batches {
            let (content_changes, expected) = changes(&current, batch);
            let before = session.parses().await;
            version += 1;
            session.change(&uri, version, content_changes).await;
            assert_eq!(session.version(&uri).await, version);
            let tree = session.tree(&uri).await;
            let after = session.parses().await;
            match parse {
                Parse::Body => assert_eq!(after, before, "{language}: {batch:?}"),
                Parse::Full => assert!(after.0 > before.0, "{language}: {batch:?}"),
            }
            // The tree spells the whole text, so it matches a fresh parse of
            // the expected text only if the document holds that text.
            session.open(&fresh, language, &expected).await;
            assert_eq!(tree, session.tree(&fresh).await, "{language}: {batch:?}");
            let close = json!({"textDocument": {"uri": fresh}});
            session.client.notify("textDocument/didClose", close).await;
            current = expected;
        }

        // A batch that leaves the text as it was writes nothing.
        let tree = session.tree(&uri).await;
        let (content_changes, _) = changes(&current, &[("count", "other"), ("other", "count")]);
        let before = session.parses().await;
        session.change(&uri, version + 1, content_changes).await;
        assert_eq!(session.version(&uri).await, version + 1);
        assert_eq!(session.tree(&uri).await, tree);
        assert_eq!(session.parses().await, before, "{language}: no-op");
        session.change(&uri, version + 2, Vec::new()).await;
        assert_eq!(session.version(&uri).await, version + 2);
        assert_eq!(session.tree(&uri).await, tree, "{language}: empty");

        // A batch with a whole-document change parses the new text in full.
        let (mut content_changes, _) = changes(text, &[("x = 1", "x = 5")]);
        content_changes.insert(0, json!({"text": text}));
        let (before, _) = session.parses().await;
        session.change(&uri, version + 3, content_changes).await;
        assert_eq!(session.version(&uri).await, version + 3);
        let tree = session.tree(&uri).await;
        assert!(tree.contains("\"5\""), "{tree}");
        assert!(session.parses().await.0 > before, "{language}: whole");

        // A reopened document holds the text and version it is opened with.
        let close = json!({"textDocument": {"uri": uri}});
        session.client.notify("textDocument/didClose", close).await;
        session.open(&uri, language, &current).await;
        assert_eq!(session.version(&uri).await, 1);
        assert!(session.tree(&uri).await.contains("count"));

        session.request("shutdown", Value::Null).await;
        session.client.notify("exit", Value::Null).await;
        assert_eq!(server.await.unwrap(), 0);
    }
}
