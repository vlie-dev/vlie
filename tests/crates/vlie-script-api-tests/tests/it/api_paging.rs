// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_starlark::args::ArgSchema;
use vlie_script_api::{
    PackagedScriptInfo,
    describe::{LIST_CHARS, named},
};

fn script_info(name: &str, description: &str) -> PackagedScriptInfo {
    PackagedScriptInfo {
        name: name.into(),
        description: description.to_owned(),
        args: ArgSchema::default(),
    }
}

#[test]
fn script_list_paging_handles_past_end_and_oversized_single_entry() {
    let scripts = vec![script_info("a", "First."), script_info("b", "Second.")];
    let packaged = vlie_script_api::packaged_scripts(move || scripts);
    let past_end = named("scripts:5", &packaged).unwrap().json();
    let past_end: serde_json::Value = serde_json::from_str(&past_end).unwrap();
    assert_eq!(past_end["members"], serde_json::json!({}));
    assert!(past_end.get("next").is_none());

    // An entry whose name alone exceeds `LIST_CHARS` yields 0 kept items
    // and must NOT emit a self-referencing `next: "scripts:0"`.
    let huge_name = "x".repeat(LIST_CHARS + 10);
    let huge = vlie_script_api::packaged_scripts(move || vec![script_info(&huge_name, "Huge.")]);
    let page = named("scripts", &huge).unwrap().json();
    let page: serde_json::Value = serde_json::from_str(&page).unwrap();
    assert_eq!(page["members"], serde_json::json!({}));
    assert!(
        page.get("next").is_none(),
        "must not emit stalled next: {page}"
    );

    // `named` accepts `:N` pagination on `scripts` and rejects it on unrelated names.
    let second = named("scripts:1", &packaged).unwrap().json();
    let second: serde_json::Value = serde_json::from_str(&second).unwrap();
    assert_eq!(
        second["members"],
        serde_json::json!({ "scripts.b": "Second." })
    );
    assert!(named("workspace:1", &packaged).is_err());
}

#[test]
fn oversized_script_entry_does_not_hide_later_entries() {
    let scripts = vlie_script_api::packaged_scripts(|| {
        vec![
            script_info(&"x".repeat(LIST_CHARS + 10), "Huge."),
            script_info("readable", "Readable."),
        ]
    });
    let first: serde_json::Value =
        serde_json::from_str(&named("scripts", &scripts).unwrap().json()).unwrap();
    assert_eq!(first["members"], serde_json::json!({}));
    assert_eq!(first["next"], "scripts:1");
    let second: serde_json::Value =
        serde_json::from_str(&named("scripts:1", &scripts).unwrap().json()).unwrap();
    assert_eq!(
        second["members"],
        serde_json::json!({"scripts.readable":"Readable."})
    );
    assert!(second.get("next").is_none());
    let oversized = vlie_script_api::packaged_scripts(|| {
        vec![
            script_info(&"x".repeat(LIST_CHARS + 10), "Huge."),
            script_info(&"y".repeat(LIST_CHARS + 10), "Also huge."),
        ]
    });
    let first: serde_json::Value =
        serde_json::from_str(&named("scripts", &oversized).unwrap().json()).unwrap();
    assert_eq!(first["members"], serde_json::json!({}));
    assert_eq!(first["next"], "scripts:1");
    let last: serde_json::Value =
        serde_json::from_str(&named("scripts:1", &oversized).unwrap().json()).unwrap();
    assert_eq!(last["members"], serde_json::json!({}));
    assert!(last.get("next").is_none());
}
