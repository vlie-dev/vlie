// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_core::ContentHash;
use vlie_ide_decorations::lenses::LensKind;
use vlie_ide_edit::code_action_api::{ActionAnchor, CodeActionData};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::uri;
use vlie_salsa::{AvailabilityLevel, TestDb};

fn payload() -> ResolveData {
    ResolveData::new(
        &Uri("file:///w/A.java".to_owned()),
        &ContentHash::of("class A {}"),
        ResolveItem::Action {
            title: "Remove unused import 'java.util.List'".to_owned(),
            code_action: CodeActionData::RemoveImport { start: 0, end: 22 },
            anchor: Some(ActionAnchor {
                code: "J50001".into(),
                args: vec!["java.util.List".into()],
                ordinal: 0,
                count: 1,
            }),
        },
    )
}

#[test]
fn a_payload_round_trips_and_knows_its_text() {
    let data = payload();
    let value = data.to_value().unwrap();
    assert_eq!(value["v"], 3);
    assert!(value["item"]["codeAction"].is_object());
    assert!(value["item"].get("fix").is_none());
    let back = ResolveData::from_value(Some(&value)).unwrap();
    assert_eq!(back, data);
    assert!(back.is_current("class A {}"));
    assert!(!back.is_current("// edited\nclass A {}"));
}

#[test]
fn a_payload_of_another_version_or_shape_names_nothing() {
    let mut value = payload().to_value().unwrap();
    value["v"] = 2.into();
    assert!(ResolveData::from_value(Some(&value)).is_none());
    let old =
        serde_json::json!({"uri": "file:///w/A.java", "fix": {"fix": "addImport", "fqn": "p.H"}});
    assert!(ResolveData::from_value(Some(&old)).is_none());
    let mut old_field = payload().to_value().unwrap();
    let action = old_field["item"].as_object_mut().unwrap();
    let data = action.remove("codeAction").unwrap();
    action.insert("fix".into(), data);
    assert!(ResolveData::from_value(Some(&old_field)).is_none());
    assert!(ResolveData::from_value(None).is_none());
}

fn sample_symbol() -> SymbolId {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p; public class Sample {}");
    db.seal_workspace();
    let sym = vlie_ide_symbol_queries::symbol_at(db.db(), file, 25.into()).unwrap();
    SymbolId::of(db.db(), &sym).unwrap()
}

#[test]
fn every_resolve_item_variant_round_trips_and_omits_absent_optional_fields() {
    let doc_uri = Uri("file:///w/Sample.kt".to_owned());
    let text = "class Sample";
    let hash = ContentHash::of(text);
    let sym = sample_symbol();

    let empty_completion = ResolveData::new(
        &doc_uri,
        &hash,
        ResolveItem::Completion {
            symbol: None,
            local: None,
            import: None,
        },
    );
    let empty_json = empty_completion.to_value().unwrap();
    assert!(empty_json["item"].get("symbol").is_none());
    assert!(empty_json["item"].get("local").is_none());
    assert!(empty_json["item"].get("import").is_none());

    for variant in [
        empty_completion.item,
        ResolveItem::Completion {
            symbol: Some(sym.clone()),
            local: Some(14),
            import: Some("p.Sample".to_owned()),
        },
        ResolveItem::Action {
            title: "Add import".to_owned(),
            code_action: CodeActionData::AddImport {
                fqn: "p.Sample".into(),
            },
            anchor: None,
        },
        ResolveItem::DocumentLink,
        ResolveItem::Symbol {
            symbol: sym.clone(),
        },
        ResolveItem::Anonymous { offset: 48 },
        ResolveItem::Lens {
            symbol: sym.clone(),
            counts: LensKind::References,
        },
        ResolveItem::Lens {
            symbol: sym.clone(),
            counts: LensKind::Implementations,
        },
        ResolveItem::InlayHint {
            parts: vec![None, Some(sym)],
        },
    ] {
        let envelope = ResolveData::new(&doc_uri, &hash, variant);
        let serialized = envelope.to_value().unwrap();
        let decoded = ResolveData::from_value(Some(&serialized)).unwrap();
        assert_eq!(decoded, envelope);
        assert_eq!(decoded.document(), doc_uri);
        assert!(decoded.is_current(text));
        assert!(!decoded.is_current("class Modified"));
    }
}

#[test]
fn malformed_json_envelopes_decode_to_none() {
    for invalid in [
        Value::Null,
        json!(true),
        json!(42),
        json!("not-an-object"),
        json!([1, 2, 3]),
        json!({"v": 0, "uri": "file:///A.java", "hash": "00", "item": {"kind": "documentLink"}}),
        json!({"v": 4, "uri": "file:///A.java", "hash": "00", "item": {"kind": "documentLink"}}),
        json!({"v": 3, "hash": "00", "item": {"kind": "documentLink"}}),
        json!({"v": 3, "uri": "file:///A.java", "item": {"kind": "documentLink"}}),
        json!({"v": 3, "uri": "file:///A.java", "hash": "00"}),
        json!({"v": 3, "uri": "file:///A.java", "hash": "00", "item": {"kind": "unknownKind"}}),
    ] {
        assert!(
            ResolveData::from_value(Some(&invalid)).is_none(),
            "unexpectedly decoded {invalid}"
        );
    }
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

#[tokio::test]
async fn resolve_handlers_handle_missing_malformed_stale_and_closed_documents() {
    let dir = tempfile::tempdir().unwrap();
    let java =
        "/** See {@link Target}. */\npublic class Target {\n    int run() { return 1; }\n}\n";
    let doc_uri = uri::from_path(&dir.path().join("Target.java"));

    let client = vlie_lsp_tests::state::closed_client();
    client.filter().set_client(json!({
        "textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}}
    }));
    let mut router = vlie_lsp::router(client);
    let _ = router.notify(note(
        "textDocument/didOpen",
        json!({
            "textDocument": {"uri": doc_uri, "languageId": "java", "version": 1, "text": java}
        }),
    ));
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);

    let link = router
        .call(req(
            "textDocument/documentLink",
            json!({"textDocument": {"uri": doc_uri}}),
        ))
        .await
        .unwrap()[0]
        .clone();
    assert!(link.get("target").is_none() && link["data"]["v"] == 3);

    // 1. Missing or malformed `data` leaves `documentLink/resolve` untouched.
    for bad in [Value::Null, json!({"broken": true})] {
        let mut copy = link.clone();
        if bad.is_null() {
            copy.as_object_mut().unwrap().remove("data");
        } else {
            copy["data"] = bad;
        }
        let unchanged = router
            .call(req("documentLink/resolve", copy.clone()))
            .await
            .unwrap();
        assert_eq!(unchanged, copy);
    }

    // 2. While `content_hash` matches, `documentLink/resolve` fills the target fragment URI.
    let resolved_link = router
        .call(req("documentLink/resolve", link.clone()))
        .await
        .unwrap();
    assert!(
        resolved_link["target"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{}#L", doc_uri.0)),
        "{resolved_link}"
    );

    // 3. Editing the document invalidates `content_hash`, refusing stale link offsets
    // and failing a shifted `codeLens/resolve` with CONTENT_MODIFIED.
    let lens = router
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": doc_uri}}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": doc_uri, "version": 2},
            "contentChanges": [{"text": format!("// shifted\n{java}")}],
        }),
    ));
    let stale_link = router
        .call(req("documentLink/resolve", link.clone()))
        .await
        .unwrap();
    assert!(stale_link.get("target").is_none(), "{stale_link}");
    assert_eq!(
        router
            .call(req("codeLens/resolve", lens.clone()))
            .await
            .unwrap_err()
            .code,
        ErrorCode::CONTENT_MODIFIED
    );

    // 4. Closing the unsaved document removes it; resolve handles the missing document cleanly.
    let _ = router.notify(note(
        "textDocument/didClose",
        json!({"textDocument": {"uri": doc_uri}}),
    ));
    let closed_link = router
        .call(req("documentLink/resolve", link))
        .await
        .unwrap();
    assert!(closed_link.get("target").is_none());
    assert_eq!(
        router
            .call(req("codeLens/resolve", lens))
            .await
            .unwrap_err()
            .code,
        ErrorCode::CONTENT_MODIFIED
    );
}
