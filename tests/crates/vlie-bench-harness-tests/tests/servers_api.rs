// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use serde_json::{Value, json};
use vlie_bench_harness::record::workspace_root;
use vlie_bench_harness::servers::{
    Description, Import, LaunchContext, Matcher, Milestone, Source, Transport, load_all,
    servers_dir,
};
use vlie_bench_harness_tests::minimal_description;
use vlie_test_support as _;

const MINIMAL: &str = include_str!("fixtures/minimal_server.toml");

fn minimal() -> Description {
    minimal_description()
}

fn context() -> LaunchContext {
    LaunchContext {
        install: PathBuf::from("/install"),
        jdk: Some(PathBuf::from("/jdk")),
        heap: "8g".to_string(),
        collector: "-XX:+UseG1GC".to_string(),
        state: PathBuf::from("/state"),
        project: PathBuf::from("/project"),
        port: None,
    }
}

#[test]
fn a_minimal_description_parses_and_validates() {
    let description = minimal();
    assert_eq!(description.id, "example");
    assert_eq!(description.import, Import::SelfImport);
    assert_eq!(description.transport, Transport::Stdio);
    description.validate().unwrap();
}

#[test]
fn a_license_off_the_osi_list_is_refused() {
    let mut description = minimal();
    description.license = "Proprietary".to_string();
    let error = description.validate().unwrap_err().to_string();
    assert!(error.contains("Proprietary"), "{error}");
    let missing = MINIMAL.replace("license = \"EPL-2.0\"\n", "");
    assert!(Description::parse("example", &missing).is_err());
}

#[test]
fn a_download_without_a_checksum_is_refused() {
    let text = MINIMAL.replace(
        "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
        "",
    );
    let description = Description::parse("example", &text).unwrap();
    let error = description.validate().unwrap_err().to_string();
    assert!(error.contains("no SHA-256"), "{error}");

    let mut malformed = minimal();
    if let Source::Archive(download) = &mut malformed.install.source {
        download.sha256 = Some("ABC".to_string());
    }
    assert!(malformed.validate().is_err());
}

#[test]
fn a_workspace_install_needs_no_checksum() {
    let text = MINIMAL
        .replace("kind = \"archive\"", "kind = \"workspace\"")
        .replace("url = \"https://example.org/example-1.0.0.tar.gz\"\n", "")
        .replace(
            "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
            "",
        );
    let description = Description::parse("example", &text).unwrap();
    assert_eq!(description.install.source, Source::Workspace);
    description.validate().unwrap();
}

/// A misspelled key in the install table, or one another kind takes, is
/// refused as it is in every other table.
#[test]
fn an_install_key_its_kind_does_not_take_is_refused() {
    for (key, line) in [
        ("sha265", "sha265 = \"00\""),
        (
            "commit",
            "commit = \"58daaa29a0e2fe22764283607da6801cf8b493b9\"",
        ),
    ] {
        let text = MINIMAL.replace("[install]\n", &format!("[install]\n{line}\n"));
        let error = format!("{:#}", Description::parse("example", &text).unwrap_err());
        assert!(error.contains(key), "{error}");
    }
    let workspace = MINIMAL.replace("kind = \"archive\"", "kind = \"workspace\"");
    let error = format!(
        "{:#}",
        Description::parse("example", &workspace).unwrap_err()
    );
    assert!(error.contains("url"), "{error}");
}

/// The archive of another commit has a checksum of its own, so only the
/// URL shows that the description names the wrong one.
#[test]
fn a_git_install_downloads_the_commit_it_names() {
    let commit = "58daaa29a0e2fe22764283607da6801cf8b493b9";
    let text = MINIMAL.replace(
        "kind = \"archive\"",
        &format!("kind = \"git\"\ncommit = \"{commit}\""),
    );
    let other = Description::parse("example", &text).unwrap();
    let error = other.validate().unwrap_err().to_string();
    assert!(error.contains(commit), "{error}");
    let named = text.replace("example-1.0.0", commit);
    Description::parse("example", &named)
        .unwrap()
        .validate()
        .unwrap();
}

/// The version names the directory an installation is unpacked in and
/// removed from.
#[test]
fn a_version_that_names_a_parent_directory_is_refused() {
    for version in [".", ".."] {
        let mut description = minimal();
        description.version = version.to_string();
        let error = description.validate().unwrap_err().to_string();
        assert!(error.contains("version"), "{error}");
    }
}

/// A path that leaves the placeholder's directory is outside the run,
/// whatever it starts with.
#[test]
fn state_that_climbs_out_of_the_run_is_refused() {
    for path in [
        "{state}/../other",
        "{project}/sub/../../other",
        "{state}cache",
        "{project}.bak",
    ] {
        let mut description = minimal();
        description.state.paths = vec![path.to_string()];
        let error = description.validate().unwrap_err().to_string();
        assert!(error.contains(path), "{error}");
    }
}

/// REQ-3940: a server left on its own collector isn't comparable.
#[test]
fn a_jvm_launch_must_use_the_shared_collector() {
    let mut description = minimal();
    description.launch.args.retain(|arg| arg != "{collector}");
    let error = description.validate().unwrap_err().to_string();
    assert!(error.contains("{collector}"), "{error}");
}

/// REQ-3986: persisted state outside the run's state directory and the
/// project's clone, such as a cache in the user's home, is shared with
/// every other process on the machine, so it is refused.
#[test]
fn state_outside_the_run_is_refused() {
    let mut description = minimal();
    description.state.paths = vec!["{state}".to_string(), "{home}/.cache/example".to_string()];
    let error = description.validate().unwrap_err().to_string();
    assert!(error.contains("{home}/.cache/example"), "{error}");
    description.state.paths = vec![
        "{state}/cache".to_string(),
        "{project}/.example".to_string(),
    ];
    description.validate().unwrap();
}

#[test]
fn a_jvm_launch_must_use_the_shared_jdk_and_heap() {
    let mut description = minimal();
    description.launch.args = vec!["java".to_string(), "-Xmx{heap}".to_string()];
    let error = description.validate().unwrap_err().to_string();
    assert!(error.contains("{jdk}"), "{error}");
    description.jvm = false;
    description.validate().unwrap();
}

#[test]
fn placeholders_expand_in_arguments_environment_and_state() {
    let description = minimal();
    let ctx = context();
    let command = description.command(&ctx);
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(command.get_program(), "/jdk/bin/java");
    assert_eq!(
        args,
        [
            "-Xmx8g",
            "-XX:+UseG1GC",
            "-jar",
            "/install/lib/example-*.jar",
            "-data",
            "/state/data"
        ]
    );
    let env: Vec<_> = command.get_envs().collect();
    assert_eq!(env.len(), 1);
    assert_eq!(env[0].1.unwrap(), "/install");
    let paths = description.state_paths(&ctx);
    assert_eq!(paths[0], PathBuf::from("/state"));
    assert_eq!(paths[1], PathBuf::from("/project/.example"));
}

#[test]
fn a_double_star_state_path_names_every_module_s_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    for module in ["", "core", "core/sub"] {
        let settings = project.join(module).join(".settings");
        std::fs::create_dir_all(settings.join(".settings")).unwrap();
        std::fs::write(project.join(module).join(".project"), "").unwrap();
    }
    let mut description = minimal();
    description.state.paths = vec![
        "{project}/**/.project".to_string(),
        "{project}/**/.settings".to_string(),
    ];
    let ctx = LaunchContext {
        install: PathBuf::from("/install"),
        jdk: None,
        heap: String::new(),
        collector: String::new(),
        state: PathBuf::from("/state"),
        project: project.to_path_buf(),
        port: None,
    };
    let mut found = description.state_paths(&ctx);
    found.sort();
    let mut expected: Vec<PathBuf> = ["", "core", "core/sub"]
        .iter()
        .flat_map(|m| {
            [
                project.join(m).join(".project"),
                project.join(m).join(".settings"),
            ]
        })
        .collect();
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
fn an_empty_collector_drops_its_argument_and_a_socket_appends_its_port() {
    let mut description = minimal();
    description.transport = Transport::Socket {
        port_arg: "--listen={port}".to_string(),
    };
    let ctx = LaunchContext {
        collector: String::new(),
        port: Some(5007),
        ..context()
    };
    let args: Vec<String> = description
        .command(&ctx)
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(!args.iter().any(String::is_empty));
    assert_eq!(args.last().map(String::as_str), Some("--listen=5007"));
}

#[test]
fn the_entry_wildcard_matches_one_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("lib")).unwrap();
    std::fs::write(dir.path().join("lib/example-1.0.jar"), "").unwrap();
    std::fs::write(dir.path().join("lib/other.jar"), "").unwrap();
    let description = minimal();
    assert_eq!(
        description.entry(dir.path()).unwrap(),
        dir.path().join("lib/example-1.0.jar")
    );
    std::fs::write(dir.path().join("lib/example-2.0.jar"), "").unwrap();
    assert!(description.entry(dir.path()).is_err());
    let mut description = description;
    std::fs::write(dir.path().join("aXbYc"), "").unwrap();
    description.install.entry = "a*b*c".to_owned();
    assert_eq!(
        description.entry(dir.path()).unwrap(),
        dir.path().join("aXbYc")
    );
    std::fs::write(dir.path().join("aXc"), "").unwrap();
    description.install.entry = "a*b".to_owned();
    assert!(description.entry(dir.path()).is_err());
}

/// Installing verifies the entry, so a name without a wildcard has to
/// exist as one with it does.
#[test]
fn a_named_entry_that_is_not_there_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut description = minimal();
    description.install.entry = "bin/server".to_string();
    let error = description.entry(dir.path()).unwrap_err().to_string();
    assert!(error.contains("bin/server"), "{error}");
    std::fs::create_dir(dir.path().join("bin")).unwrap();
    std::fs::write(dir.path().join("bin/server"), "").unwrap();
    assert_eq!(
        description.entry(dir.path()).unwrap(),
        dir.path().join("bin/server")
    );
}

#[test]
fn a_matcher_reads_a_pointer_into_params() {
    let matcher = &minimal().readiness[&Milestone::Indexed][0];
    let ready = json!({"jsonrpc": "2.0", "method": "language/status",
        "params": {"type": "ProjectStatus", "message": "OK"}});
    let early = json!({"jsonrpc": "2.0", "method": "language/status",
        "params": {"type": "ServiceReady", "message": "ServiceReady"}});
    let other = json!({"jsonrpc": "2.0", "method": "$/progress",
        "params": {"type": "ProjectStatus"}});
    assert!(matcher.matches(&ready));
    assert!(!matcher.matches(&early));
    assert!(!matcher.matches(&other));
    let present = Matcher {
        method: "$/progress".to_string(),
        pointer: Some("/value/kind".to_string()),
        equals: None,
    };
    assert!(
        present.matches(&json!({"method": "$/progress", "params": {"value": {"kind": "end"}}}))
    );
    assert!(!present.matches(&json!({"method": "$/progress", "params": {"token": 1}})));
}

#[test]
fn configuration_answers_each_item_by_section() {
    let description = minimal();
    let request = json!({"jsonrpc": "2.0", "id": 3, "method": "workspace/configuration",
    "params": {"items": [
        {"section": "java"},
        {"section": "java.telemetry"},
        {"section": "java.home"},
        {"section": "kotlin"},
        {"scopeUri": "file:///p"}
    ]}});
    let answer = description.configuration(&request);
    assert_eq!(
        answer,
        json!([
            {"telemetry": {"enabled": false}},
            {"enabled": false},
            "/jdk",
            null,
            description.settings.configuration
        ])
    );
    assert_eq!(description.configuration(&request["params"]), answer);
}

/// Every committed description parses and validates, so a broken one
/// fails the test run rather than the next comparison.
#[test]
fn every_committed_description_validates() {
    let dir = servers_dir(&workspace_root().unwrap());
    let descriptions = load_all(&dir).unwrap();
    let ids: Vec<&str> = descriptions.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["java-language-server", "jdtls", "nbcode", "vlie"]);
    let capabilities: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("client-capabilities.json")).unwrap(),
    )
    .unwrap();
    assert!(capabilities["textDocument"].is_object());
    assert!(capabilities["workspace"].is_object());
}
