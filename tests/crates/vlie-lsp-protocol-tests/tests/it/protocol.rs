// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::{Value, json};
use vlie_lsp_protocol::protocol::initialization::Options;
use vlie_lsp_protocol::protocol::{
    COMMAND_NAMES, CUSTOM_REQUESTS, EDITOR_PROTOCOL, INPUT_REQUEST_METHOD, ITEM_TREE_METHOD,
    METRICS_METHOD, SERVER_REQUESTS, SYNC_STATUS_METHOD, SYNTAX_TREE_METHOD, TEXT_SEARCH_METHOD,
    execute_command_options, experimental, workspace_options,
};
use vlie_lsp_protocol::recency::ACCEPTED;
use vlie_lsp_protocol::registration::EXPLAIN_KIND;
use vlie_lsp_protocol::settings::{SETTINGS, settings_schema};
use vlie_lsp_protocol::uri::LIBRARY_SCHEME;
use vlie_project_model::TrustPolicy;

/// REQ-3681, SPC-0260: the whole contract an editor extension reads before it uses anything of
/// Vlie's own. A change here is a change of the protocol, whose number has to follow.
#[test]
fn the_experimental_capability_is_the_contract_of_the_editors() {
    assert_eq!(
        experimental(),
        json!({"vlie": {
            "protocol": 14,
            "requests": ["vlie/syntaxTree", "vlie/itemTree", "vlie/metrics", "vlie/textSearch"],
            "serverRequests": ["vlie/inputRequest"],
            "commands": [
                "vlie.sync",
                "vlie.restart",
                "vlie.showReferences",
                "vlie.openBuildFile",
                "vlie.explainActionKind",
                "vlie.applyCodeAction",
                "vlie.refactorWithOptions",
                "vlie.completion.accepted",
            ],
            "settings": [
                "vlie.telemetry",
                "vlie.sync",
                "vlie.inlayHints.types",
                "vlie.inlayHints.parameterNames",
                "vlie.inlayHints.lambdaReceivers",
                "vlie.inlayHints.lambdaReturns",
                "vlie.formatOnSave",
                "vlie.captureBuildDiagnostics",
                "vlie.syncEnvironmentFile",
                "vlie.syncLoginShell",
            ],
            "initializationOptions": ["jobs", "telemetry", "trusted"],
            "uriSchemes": ["vlie-lib"],
            "notifications": ["vlie/syncStatus"],
        }})
    );
    assert_eq!(EDITOR_PROTOCOL, 14);
}

/// Every name is the protocol's own, and none is listed twice.
#[test]
fn the_names_of_the_protocol_are_distinct() {
    let names: Vec<_> = COMMAND_NAMES.iter().chain(&CUSTOM_REQUESTS).collect();
    let distinct: BTreeSet<_> = names.iter().collect();
    assert_eq!(distinct.len(), names.len());
    assert!(COMMAND_NAMES.iter().all(|name| name.starts_with("vlie.")));
    assert!(CUSTOM_REQUESTS.iter().all(|name| name.starts_with("vlie/")));
}

/// The standard capability and the protocol's own list name the same commands.
#[test]
fn every_command_is_advertised() {
    assert_eq!(
        serde_json::to_value(execute_command_options()).unwrap(),
        json!({"commands": COMMAND_NAMES})
    );
}

/// SPC-0260: folders and sources are watched for each operation. `willCreate`, which fills a new
/// file, is for files alone and left out for a client that the server doesn't offer it.
#[test]
fn the_workspace_options_list_each_file_operation() {
    let files = json!({"pattern": {"glob": "**/*.{java,kt,kts}", "matches": "file"}});
    let folders = json!({"pattern": {"glob": "**/*", "matches": "folder"}});
    let both = json!({"filters": [files, folders]});
    for will_create in [false, true] {
        let mut operations = json!({
            "didCreate": both, "didRename": both, "didDelete": both,
            "willRename": both, "willDelete": both
        });
        if will_create {
            operations["willCreate"] = json!({"filters": [files]});
        }
        let options: Value = serde_json::to_value(workspace_options(will_create)).unwrap();
        assert_eq!(
            options,
            json!({
                "workspaceFolders": {"supported": true, "changeNotifications": true},
                "fileOperations": operations
            }),
            "willCreate: {will_create}"
        );
    }
}

#[test]
fn exported_method_command_and_scheme_constants_match_advertised_vectors() {
    assert_eq!(SYNTAX_TREE_METHOD, "vlie/syntaxTree");
    assert_eq!(ITEM_TREE_METHOD, "vlie/itemTree");
    assert_eq!(METRICS_METHOD, "vlie/metrics");
    assert_eq!(TEXT_SEARCH_METHOD, "vlie/textSearch");
    assert_eq!(INPUT_REQUEST_METHOD, "vlie/inputRequest");
    assert_eq!(SYNC_STATUS_METHOD, "vlie/syncStatus");

    assert_eq!(
        CUSTOM_REQUESTS,
        [
            SYNTAX_TREE_METHOD,
            ITEM_TREE_METHOD,
            METRICS_METHOD,
            TEXT_SEARCH_METHOD,
        ]
    );
    assert_eq!(SERVER_REQUESTS, [INPUT_REQUEST_METHOD]);
    assert!(COMMAND_NAMES.contains(&EXPLAIN_KIND));
    assert!(COMMAND_NAMES.contains(&ACCEPTED));

    let vlie = &experimental()["vlie"];
    assert_eq!(vlie["uriSchemes"], json!([LIBRARY_SCHEME]));
    assert_eq!(vlie["notifications"], json!([SYNC_STATUS_METHOD]));
    assert_eq!(vlie["serverRequests"], json!(SERVER_REQUESTS));
}

#[test]
fn every_experimental_list_is_non_empty_unique_and_disjoint_across_categories() {
    let root = experimental();
    let top = root.as_object().unwrap();
    assert_eq!(top.len(), 1);

    let vlie = top["vlie"].as_object().unwrap();
    assert_eq!(vlie.len(), 8);
    assert_eq!(vlie["protocol"].as_u64(), Some(u64::from(EDITOR_PROTOCOL)));

    let list_keys = [
        "requests",
        "serverRequests",
        "commands",
        "settings",
        "initializationOptions",
        "uriSchemes",
        "notifications",
    ];

    let mut per_category = std::collections::BTreeMap::new();
    for key in list_keys {
        let items = vlie[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} must be an array"));
        assert!(!items.is_empty(), "{key} must be non-empty");

        let mut local_seen = BTreeSet::new();
        for item in items {
            let name = item
                .as_str()
                .unwrap_or_else(|| panic!("{key} element must be a string"));
            assert!(!name.is_empty(), "{key} contains empty string");
            assert!(local_seen.insert(name), "duplicate {name:?} in {key}");
        }
        per_category.insert(key, local_seen);
    }

    let mut method_seen = BTreeSet::new();
    for key in [
        "requests",
        "serverRequests",
        "notifications",
        "initializationOptions",
        "uriSchemes",
    ] {
        for &name in &per_category[key] {
            assert!(
                method_seen.insert(name),
                "{name:?} appears in multiple wire/option lists"
            );
        }
    }
    let command_setting_overlap: Vec<&str> = per_category["commands"]
        .intersection(&per_category["settings"])
        .copied()
        .collect();
    assert_eq!(command_setting_overlap, vec!["vlie.sync"]);

    for key in ["requests", "serverRequests", "notifications"] {
        for item in vlie[key].as_array().unwrap() {
            let method = item.as_str().unwrap();
            let suffix = method
                .strip_prefix("vlie/")
                .unwrap_or_else(|| panic!("{key} entry {method} missing vlie/ prefix"));
            assert!(!suffix.is_empty());
        }
    }

    for key in ["commands", "settings"] {
        for item in vlie[key].as_array().unwrap() {
            let dotted = item.as_str().unwrap();
            let suffix = dotted
                .strip_prefix("vlie.")
                .unwrap_or_else(|| panic!("{key} entry {dotted} missing vlie. prefix"));
            assert!(!suffix.is_empty());
        }
    }
}

#[test]
fn experimental_settings_and_initialization_options_align_with_settings_and_options_parsers() {
    let vlie = &experimental()["vlie"];

    let advertised_settings: Vec<&str> = vlie["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let table_settings: Vec<String> = SETTINGS.iter().map(|s| format!("vlie.{}", s.key)).collect();
    let table_refs: Vec<&str> = table_settings.iter().map(String::as_str).collect();
    assert_eq!(advertised_settings, table_refs);

    let schema = settings_schema();
    let schema_props = schema["properties"].as_object().unwrap();
    assert_eq!(schema_props.len(), advertised_settings.len());
    for key in &advertised_settings {
        assert!(schema_props.contains_key(*key), "schema missing {key}");
    }

    let advertised_init: Vec<&str> = vlie["initializationOptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(advertised_init, ["jobs", "telemetry", "trusted"]);

    // Verify each advertised initialization option key actively mutates `Options::read`.
    for &key in &advertised_init {
        let probe = match key {
            "jobs" => json!({"jobs": 4}),
            "telemetry" => json!({"telemetry": true}),
            "trusted" => json!({"trusted": false}),
            other => panic!("untested initializationOption {other}"),
        };
        let parsed = Options::read(Some(&probe));
        let changed =
            parsed.jobs.is_some() || parsed.telemetry || parsed.trust != TrustPolicy::UserList;
        assert!(
            changed,
            "advertised key {key} had no effect on Options::read"
        );
    }

    let exec = execute_command_options();
    assert_eq!(exec.commands.len(), COMMAND_NAMES.len());
    assert!(exec.work_done_progress_options.work_done_progress.is_none());
}
