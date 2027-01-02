// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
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

/// Of the folders' sections, the first that sets a key to a value it takes
/// decides the key, each key for itself.
#[test]
fn the_first_folder_that_sets_a_key_decides_it() {
    let settings = EditorSettings::from_sections(&[
        json!({"telemetry": null, "sync": "sometimes"}),
        json!({
            "telemetry": true,
            "sync": "automatic",
            "inlayHints": {"parameterNames": false},
        }),
        json!({
            "telemetry": false,
            "inlayHints": {"types": false, "parameterNames": true},
        }),
    ]);
    assert_eq!(
        settings,
        EditorSettings {
            telemetry: true,
            sync: SyncMode::Automatic,
            inlay_hints: vlie_ide_decorations::inlay_hints::HintKinds {
                types: false,
                parameter_names: false,
                lambda_receivers: true,
                lambda_returns: true,
            },
            format_on_save: false,
            capture_build_diagnostics: true,
            sync_environment: Default::default(),
        }
    );
}

/// A value a setting doesn't take is as good as none.
#[test]
fn a_value_of_another_type_sets_nothing() {
    let unset = EditorSettings::default();
    for section in [
        json!(null),
        json!([]),
        json!("automatic"),
        json!({}),
        json!({"telemetry": "true"}),
        json!({"telemetry": 1}),
        json!({"sync": true}),
        json!({"sync": "Automatic"}),
        json!({"sync": null}),
        json!({"inlayHints": false}),
        json!({"inlayHints": {"types": 0}}),
        json!({"inlayHints.types": false}),
        json!({"syncEnvironmentFile": ["sync.env"]}),
        json!({"syncEnvironmentFile": ""}),
        json!({"vlie": {"telemetry": true}}),
    ] {
        assert_eq!(
            EditorSettings::from_sections(std::slice::from_ref(&section)),
            unset,
            "{section}"
        );
    }
}

/// An empty file name is the setting's default, and a folder can set it: the
/// folders after it don't count.
#[test]
fn an_empty_environment_file_turns_a_later_folders_off() {
    let file = |sections: &[serde_json::Value]| {
        EditorSettings::from_sections(sections)
            .sync_environment
            .file
    };
    let named = json!({"syncEnvironmentFile": "proxy settings.env"});
    let empty = json!({"syncEnvironmentFile": ""});
    assert_eq!(
        file(&[json!({}), named.clone()]).as_deref(),
        Some(std::path::Path::new("proxy settings.env"))
    );
    assert_eq!(file(&[empty, named]), None);
}

/// The schema of each setting says its type, and the defaults an editor shows
/// are the ones the server uses.
#[test]
fn the_schema_states_each_type_and_default() {
    let schema = settings_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["type"], "object");
    let mut defaults = json!({});
    for setting in SETTINGS {
        let property = &schema["properties"][format!("vlie.{}", setting.key)];
        let kind = match setting.kind {
            SettingKind::Flag(_) => "boolean",
            SettingKind::Choice(_) | SettingKind::Text => "string",
        };
        assert_eq!(property["type"], kind, "{}", setting.key);
        let listed = property.get("enum").is_some();
        let choice = matches!(setting.kind, SettingKind::Choice(_));
        assert_eq!(listed, choice, "{}", setting.key);
        assert_eq!(property["description"], setting.description);
        let mut value = &mut defaults;
        for key in setting.key.split('.') {
            value = &mut value[key];
        }
        *value = property["default"].clone();
    }
    assert_eq!(
        EditorSettings::from_sections(&[defaults]),
        EditorSettings::default()
    );
}

#[test]
fn sync_mode_defaults_to_ask_and_distinguishes_variants() {
    let default_mode = SyncMode::default();
    let copied = default_mode;
    assert_eq!(default_mode, SyncMode::Ask);
    assert_eq!(copied, SyncMode::Ask);
    assert_ne!(SyncMode::Ask, SyncMode::Automatic);
    assert_eq!(format!("{:?}", SyncMode::Ask), "Ask");
    assert_eq!(format!("{:?}", SyncMode::Automatic), "Automatic");
}

#[test]
fn every_setting_skips_invalid_earlier_folders_and_locks_in_the_first_valid_folder() {
    let cases: [(&str, Value, Value, Value); 10] = [
        ("telemetry", json!("yes"), json!(true), json!(false)),
        ("sync", json!("manual"), json!("automatic"), json!("ask")),
        ("inlayHints.types", json!(1), json!(false), json!(true)),
        (
            "inlayHints.parameterNames",
            json!("false"),
            json!(false),
            json!(true),
        ),
        (
            "inlayHints.lambdaReceivers",
            json!([]),
            json!(false),
            json!(true),
        ),
        (
            "inlayHints.lambdaReturns",
            json!({}),
            json!(false),
            json!(true),
        ),
        ("formatOnSave", json!(0), json!(true), json!(false)),
        (
            "captureBuildDiagnostics",
            json!("off"),
            json!(false),
            json!(true),
        ),
        (
            "syncEnvironmentFile",
            json!(42),
            json!("env/first.env"),
            json!("env/second.env"),
        ),
        ("syncLoginShell", json!("1"), json!(true), json!(false)),
    ];

    let build_section = |dotted: &str, leaf: &Value| {
        dotted
            .rsplit('.')
            .fold(leaf.clone(), |inner, part| json!({part: inner}))
    };

    for (key, invalid, chosen, ignored_later) in &cases {
        let folder_zero = build_section(key, invalid);
        let folder_one = build_section(key, chosen);
        let folder_two = build_section(key, ignored_later);

        let across_three = EditorSettings::from_sections(&[
            folder_zero.clone(),
            folder_one.clone(),
            folder_two.clone(),
        ]);
        let direct = EditorSettings::from_sections(std::slice::from_ref(&folder_one));
        assert_eq!(across_three, direct, "first valid wins for {key}");

        let explicit_default_first =
            EditorSettings::from_sections(&[folder_zero, folder_two.clone(), folder_one]);
        let direct_default = EditorSettings::from_sections(&[folder_two]);
        assert_eq!(
            explicit_default_first, direct_default,
            "explicit default in earlier folder wins for {key}"
        );
    }
}

#[test]
fn partial_inlay_hint_objects_merge_key_by_key_across_workspace_folders() {
    let sections = [
        json!({"inlayHints": "not-an-object"}),
        json!({
            "inlayHints": {
                "types": false,
                "parameterNames": "not-a-bool",
                "unknownHint": false,
            }
        }),
        json!({
            "inlayHints": {
                "types": true,
                "parameterNames": false,
                "lambdaReceivers": null,
            }
        }),
        json!({
            "inlayHints": {
                "parameterNames": true,
                "lambdaReceivers": false,
                "lambdaReturns": false,
            }
        }),
        json!({
            "inlayHints": {
                "lambdaReceivers": true,
                "lambdaReturns": true,
            }
        }),
    ];

    let parsed = EditorSettings::from_sections(&sections);
    assert_eq!(
        parsed.inlay_hints,
        vlie_ide_decorations::inlay_hints::HintKinds {
            types: false,
            parameter_names: false,
            lambda_receivers: false,
            lambda_returns: false,
        }
    );
}

#[test]
fn sync_environment_file_distinguishes_empty_whitespace_and_nested_paths() {
    let read_file = |sections: &[serde_json::Value]| {
        EditorSettings::from_sections(sections)
            .sync_environment
            .file
            .map(|p| p.to_string_lossy().into_owned())
    };

    assert_eq!(
        read_file(&[
            json!({"syncEnvironmentFile": null}),
            json!({"syncEnvironmentFile": "   "}),
            json!({"syncEnvironmentFile": "fallback.env"}),
        ]),
        Some("   ".to_owned())
    );
    assert_eq!(
        read_file(&[
            json!({"syncEnvironmentFile": false}),
            json!({"syncEnvironmentFile": ""}),
            json!({"syncEnvironmentFile": "fallback.env"}),
        ]),
        None
    );
    assert_eq!(
        read_file(&[json!({"syncEnvironmentFile": "config/sub dir/build.env"})]),
        Some("config/sub dir/build.env".to_owned())
    );
    assert_eq!(
        read_file(&[json!({"syncEnvironmentFile": "/opt/vlie/my env/vars.env"})]),
        Some("/opt/vlie/my env/vars.env".to_owned())
    );

    let combined = EditorSettings::from_sections(&[
        json!({"syncEnvironmentFile": "ci/proxy.env", "syncLoginShell": "invalid"}),
        json!({"syncEnvironmentFile": "ignored.env", "syncLoginShell": true}),
    ]);
    assert_eq!(
        combined.sync_environment.file.as_deref(),
        Some(std::path::Path::new("ci/proxy.env"))
    );
    assert!(combined.sync_environment.login_shell);
}

#[test]
fn settings_schema_matches_every_property_type_enum_default_and_description() {
    let schema = settings_schema();
    let top = schema.as_object().unwrap();
    assert_eq!(top.len(), 4);
    assert_eq!(
        top["$schema"],
        json!("https://json-schema.org/draft/2020-12/schema")
    );
    assert_eq!(top["title"], json!("Vlie editor settings"));
    assert_eq!(top["type"], json!("object"));

    let props = top["properties"].as_object().unwrap();
    assert_eq!(props.len(), 10);
    assert_eq!(SETTINGS.len(), 10);

    let expected_specs: [(&str, &str, Value, Option<&[&str]>); 10] = [
        ("vlie.telemetry", "boolean", json!(false), None),
        (
            "vlie.sync",
            "string",
            json!("ask"),
            Some(&["ask", "automatic"]),
        ),
        ("vlie.inlayHints.types", "boolean", json!(true), None),
        (
            "vlie.inlayHints.parameterNames",
            "boolean",
            json!(true),
            None,
        ),
        (
            "vlie.inlayHints.lambdaReceivers",
            "boolean",
            json!(true),
            None,
        ),
        (
            "vlie.inlayHints.lambdaReturns",
            "boolean",
            json!(true),
            None,
        ),
        ("vlie.formatOnSave", "boolean", json!(false), None),
        ("vlie.captureBuildDiagnostics", "boolean", json!(true), None),
        ("vlie.syncEnvironmentFile", "string", json!(""), None),
        ("vlie.syncLoginShell", "boolean", json!(false), None),
    ];

    for (index, (full_key, expected_type, expected_default, expected_enum)) in
        expected_specs.into_iter().enumerate()
    {
        let setting = SETTINGS[index];
        assert_eq!(format!("vlie.{}", setting.key), full_key);
        assert!(!setting.description.is_empty());

        let prop = props[full_key].as_object().unwrap();
        assert_eq!(prop["type"], json!(expected_type), "{full_key}");
        assert_eq!(prop["default"], expected_default, "{full_key}");
        assert_eq!(
            prop["description"],
            json!(setting.description),
            "{full_key}"
        );
        match expected_enum {
            Some(choices) => {
                assert_eq!(prop.len(), 4, "{full_key}");
                assert_eq!(prop["enum"], json!(choices), "{full_key}");
            }
            None => {
                assert_eq!(prop.len(), 3, "{full_key}");
                assert!(!prop.contains_key("enum"), "{full_key}");
            }
        }
    }
}
