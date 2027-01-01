// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use vlie_core::ContentHash;
use vlie_ide_edit::code_action_api::{ActionAnchor, CodeActionData};
use vlie_lsp_protocol::resolve::{ResolveData, ResolveItem};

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
