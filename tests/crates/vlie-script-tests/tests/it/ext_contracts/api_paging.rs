// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_extension_starlark::args::ArgSchema;
    use vlie_script_api::{
        PackagedScriptInfo,
        describe::{LIST_CHARS, named, script_list},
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
        let past_end = script_list(&scripts, 5).json();
        let past_end: serde_json::Value = serde_json::from_str(&past_end).unwrap();
        assert_eq!(past_end["members"], serde_json::json!({}));
        assert!(past_end.get("next").is_none());

        // An entry whose name alone exceeds `LIST_CHARS` yields 0 kept items
        // and must NOT emit a self-referencing `next: "scripts:0"`.
        let huge_name = "x".repeat(LIST_CHARS + 10);
        let huge = vec![script_info(&huge_name, "Huge.")];
        let page = script_list(&huge, 0).json();
        let page: serde_json::Value = serde_json::from_str(&page).unwrap();
        assert_eq!(page["members"], serde_json::json!({}));
        assert!(
            page.get("next").is_none(),
            "must not emit stalled next: {page}"
        );

        // `named` accepts `:N` pagination on `scripts` and rejects it on unrelated names.
        let packaged = vlie_script_api::packaged_scripts(move || scripts);
        let second = named("scripts:1", &packaged).unwrap().json();
        let second: serde_json::Value = serde_json::from_str(&second).unwrap();
        assert_eq!(
            second["members"],
            serde_json::json!({ "scripts.b": "Second." })
        );
        assert!(named("workspace:1", &packaged).is_err());
    }
}
