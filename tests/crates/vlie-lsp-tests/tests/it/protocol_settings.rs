// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_lsp_protocol::settings::{
    EditorSettings, SETTINGS, SettingKind, SyncMode, settings_schema,
};

/// REQ-9951: each table entry drives exactly one field of the settings,
/// so a field read past the table, or an entry nothing reads, fails, and
/// the schema lists exactly the table's keys.
#[test]
fn the_settings_table_is_what_the_server_reads() {
    let defaults = EditorSettings::default();
    let fields = |s: EditorSettings| {
        [
            json!(s.telemetry),
            json!(match s.sync {
                SyncMode::Ask => "ask",
                SyncMode::Automatic => "automatic",
            }),
            json!(s.inlay_hints.types),
            json!(s.inlay_hints.parameter_names),
            json!(s.inlay_hints.lambda_receivers),
            json!(s.inlay_hints.lambda_returns),
            json!(s.format_on_save),
            json!(s.capture_build_diagnostics),
            json!(
                s.sync_environment
                    .file
                    .map_or_else(String::new, |file| file.display().to_string())
            ),
            json!(s.sync_environment.login_shell),
        ]
    };
    assert_eq!(
        fields(defaults.clone()),
        SETTINGS.map(|setting| match setting.kind {
            SettingKind::Flag(default) => json!(default),
            SettingKind::Choice(values) => json!(values[0]),
            SettingKind::Text => json!(""),
        }),
        "each field defaults to its entry's default"
    );
    for (n, setting) in SETTINGS.iter().enumerate() {
        let mut section = json!({});
        let mut value = &mut section;
        for key in setting.key.split('.') {
            value = &mut value[key];
        }
        *value = match setting.kind {
            SettingKind::Flag(default) => json!(!default),
            SettingKind::Choice(values) => json!(values[1]),
            SettingKind::Text => json!("sync.env"),
        };
        let changed: Vec<usize> = fields(EditorSettings::from_sections(&[section]))
            .iter()
            .zip(fields(defaults.clone()))
            .enumerate()
            .filter(|(_, (now, before))| **now != *before)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(changed, [n], "{} drives its own field", setting.key);
    }
    let schema = settings_schema();
    let mut keys: Vec<String> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    let mut expected: Vec<String> = SETTINGS.iter().map(|s| format!("vlie.{}", s.key)).collect();
    expected.sort();
    assert_eq!(keys, expected);
    assert_eq!(schema["properties"]["vlie.telemetry"]["default"], false);
    let sync = SETTINGS
        .iter()
        .find(|setting| setting.key == "sync")
        .unwrap();
    assert_eq!(
        schema["properties"]["vlie.sync"],
        json!({
            "type": "string",
            "enum": ["ask", "automatic"],
            "default": "ask",
            "description": sync.description,
        })
    );
}
