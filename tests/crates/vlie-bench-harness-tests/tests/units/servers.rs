// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vlie_bench_harness::servers::{
    Description, Download, LaunchContext, Matcher, Source, Transport, load_all, servers_dir,
    validate_download,
};
use vlie_bench_harness_tests::minimal_description;

const MINIMAL: &str = include_str!("../fixtures/minimal_server.toml");

fn refusal(change: impl FnOnce(&mut Description)) -> Option<String> {
    let mut description = minimal_description();
    change(&mut description);
    description.validate().err().map(|e| e.to_string())
}

#[test]
fn each_missing_or_malformed_field_is_refused() {
    type Change = fn(&mut Description);
    let cases: [(&str, Change); 9] = [
        ("name", |d| d.name = " ".into()),
        ("version", |d| d.version = String::new()),
        ("license", |d| d.license = "Apache-2".into()),
        ("entry", |d| d.install.entry = " ".into()),
        ("program", |d| d.launch.args.clear()),
        ("heap", |d| d.launch.args.retain(|a| !a.contains("{heap}"))),
        ("port", |d| {
            d.transport = Transport::Socket {
                port_arg: "--port".into(),
            }
        }),
        ("pointer", |d| {
            d.readiness.insert(
                vlie_bench_harness::servers::Milestone::Settled,
                vec![Matcher {
                    method: "m".into(),
                    pointer: Some("value".into()),
                    equals: None,
                }],
            );
        }),
        ("delay", |d| d.diagnostics_delay = "\n".into()),
    ];
    for (name, change) in cases {
        assert!(refusal(change).is_some(), "case: {name}");
    }
}

#[test]
fn a_socket_transport_with_a_port_placeholder_is_accepted() {
    let socket = |d: &mut Description| {
        d.transport = Transport::Socket {
            port_arg: "--listen={port}".into(),
        }
    };
    assert_eq!(refusal(socket), None);
}

#[test]
fn a_download_needs_a_url_and_sixty_four_lowercase_hex_digits() {
    for (url, sha256, ok) in [
        ("u", Some("0123456789abcdef".repeat(4)), true),
        (" ", Some("0".repeat(64)), false),
        ("u", None, false),
        ("u", Some("0".repeat(63)), false),
        ("u", Some("0".repeat(65)), false),
        ("u", Some("A".repeat(64)), false),
        ("u", Some("g".repeat(64)), false),
    ] {
        let download = Download {
            url: url.into(),
            sha256: sha256.clone(),
            strip: 0,
        };
        let got = validate_download("id", &download);
        assert_eq!(got.is_ok(), ok, "url {url:?}, sha256 {sha256:?}");
    }
}

#[test]
fn a_git_commit_is_forty_lowercase_hex_digits() {
    for (commit, ok) in [
        ("a".repeat(40), true),
        ("a".repeat(39), false),
        ("A".repeat(40), false),
        ("main".into(), false),
    ] {
        let got = refusal(|d| {
            d.install.source = Source::Git {
                commit: commit.clone(),
                download: Download {
                    url: format!("https://example.org/{commit}.zip"),
                    sha256: Some("0".repeat(64)),
                    strip: 0,
                },
            }
        });
        assert_eq!(got.is_none(), ok, "commit: {commit}");
    }
}

/// The kinds of `[install]` table, each with the keys it needs.
#[test]
fn each_install_kind_takes_and_needs_its_own_keys() {
    let parse = |table: &str| {
        let start = MINIMAL.find("[install]").unwrap();
        let end = MINIMAL.find("[launch]").unwrap();
        let text = format!(
            "{}[install]\n{table}\nentry = \"e\"\n{}",
            &MINIMAL[..start],
            &MINIMAL[end..]
        );
        Description::parse("x", &text).map(|d| d.install.source)
    };
    let download = |strip| Download {
        url: "u".into(),
        sha256: None,
        strip,
    };
    for (table, source) in [
        (
            "kind = \"archive\"\nurl = \"u\"",
            Some(Source::Archive(download(0))),
        ),
        (
            "kind = \"vsix\"\nurl = \"u\"\nstrip = 2",
            Some(Source::Vsix(download(2))),
        ),
        (
            "kind = \"git\"\ncommit = \"c\"\nurl = \"u\"",
            Some(Source::Git {
                commit: "c".into(),
                download: download(0),
            }),
        ),
        ("kind = \"workspace\"", Some(Source::Workspace)),
        ("kind = \"git\"\nurl = \"u\"", None),
        ("kind = \"git\"\ncommit = \"c\"", None),
        ("kind = \"archive\"", None),
        ("kind = \"vsix\"", None),
        ("kind = \"workspace\"\nstrip = 1", None),
        ("kind = \"workspace\"\nsha256 = \"0\"", None),
        ("kind = \"vsix\"\nurl = \"u\"\ncommit = \"c\"", None),
        ("kind = \"tarball\"\nurl = \"u\"", None),
    ] {
        assert_eq!(parse(table).ok(), source, "table: {table}");
    }
}

#[test]
fn only_the_checkout_has_no_download() {
    assert_eq!(Source::Workspace.download(), None);
    let source = minimal_description().install.source;
    assert!(source.download().is_some());
}

#[test]
fn a_matcher_compares_params_when_it_has_no_pointer() {
    let matcher = |equals: Option<Value>| Matcher {
        method: "m".into(),
        pointer: None,
        equals,
    };
    let message = json!({"method": "m", "params": [1]});
    assert!(matcher(None).matches(&message));
    assert!(matcher(None).matches(&json!({"method": "m"})));
    assert!(matcher(Some(json!([1]))).matches(&message));
    assert!(!matcher(Some(json!([2]))).matches(&message));
    assert!(!matcher(None).matches(&json!({"id": 1, "result": 1})));
}

fn context(jdk: Option<&str>, port: Option<u16>) -> LaunchContext {
    LaunchContext {
        install: PathBuf::from("/i"),
        jdk: jdk.map(PathBuf::from),
        heap: "1g".into(),
        collector: "-XX:+C".into(),
        state: PathBuf::from("/s"),
        project: PathBuf::from("/p"),
        port,
    }
}

#[test]
fn a_placeholder_without_a_value_stays_so_the_launch_names_it() {
    let mut description = minimal_description();
    description.launch.args = vec!["{jdk}".into(), "{port}".into(), "{os}".into()];
    let command = description.command(&context(None, None));
    assert_eq!(command.get_program(), "{jdk}");
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args[0], "{port}");
    assert!(["linux", "mac", "win"].iter().any(|os| args[1] == *os));
    assert_eq!(command.get_current_dir(), Some(Path::new("/p")));
}

#[test]
fn an_import_command_exists_only_for_a_model_import_with_a_program() {
    use vlie_bench_harness::servers::Import;
    let mut description = minimal_description();
    let ctx = context(None, None);
    assert!(description.import_command(&ctx).is_none());
    description.import = Import::Model { command: vec![] };
    assert!(description.import_command(&ctx).is_none());
    description.import = Import::Model {
        command: vec!["{install}/sync".into(), "--dir={project}".into()],
    };
    let command = description.import_command(&ctx).unwrap();
    assert_eq!(command.get_program(), "/i/sync");
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["--dir=/p"]);
    assert_eq!(command.get_current_dir(), Some(Path::new("/p")));
}

#[test]
fn a_configuration_request_without_items_has_an_empty_answer() {
    let description = minimal_description();
    for request in [json!({}), json!({"params": {"items": 3}})] {
        assert_eq!(description.configuration(&request), json!([]), "{request}");
    }
}

/// A wildcard's parts have to occur in order without overlapping.
#[test]
fn an_entry_wildcard_matches_its_parts_in_order() {
    for (pattern, name, matches) in [
        ("*", "x", true),
        ("a*", "a", true),
        ("*.jar", "x.jar", true),
        ("a*a", "a", false),
        ("a*a", "aa", true),
        ("a*b*c", "a-b-c", true),
        ("a*b*c", "a-c-b", false),
        ("a*bc*c", "abc", false),
        ("a*.jar", "b.jar", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), "").unwrap();
        let mut description = minimal_description();
        description.install.entry = pattern.into();
        let got = description.entry(dir.path()).is_ok();
        assert_eq!(got, matches, "pattern {pattern}, name {name}");
    }
}

#[test]
fn a_session_reads_the_whole_installation_or_the_checkouts_entry() {
    let mut description = minimal_description();
    let install = Path::new("/nowhere");
    assert_eq!(description.installed_files(install), install);
    description.install.source = Source::Workspace;
    description.install.entry = "bin/s".into();
    assert_eq!(
        description.installed_files(install),
        Path::new("/nowhere/bin/s")
    );
}

#[test]
fn descriptions_load_sorted_without_the_jdk_pin_and_other_files() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("b.toml", MINIMAL),
        ("a.toml", MINIMAL),
        ("jdk.toml", "not a description"),
        ("notes.md", "not a description"),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let loaded = load_all(dir.path()).unwrap();
    let ids: Vec<&str> = loaded.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let invalid = MINIMAL.replace("EPL-2.0", "Proprietary");
    std::fs::write(dir.path().join("c.toml"), invalid).unwrap();
    assert!(load_all(dir.path()).is_err());
    assert!(load_all(&dir.path().join("absent")).is_err());
}

#[test]
fn descriptions_live_in_this_crate() {
    assert_eq!(
        servers_dir(Path::new("/repo")),
        Path::new("/repo/crates/tools/vlie-bench-harness/servers")
    );
}

#[test]
fn startup_sessions_follow_the_server_persistence_contract() {
    let mut desc = vlie_bench_harness_tests::minimal_description();
    for (persists, expected) in [(false, &["cold"][..]), (true, &["cold", "warm"][..])] {
        desc.state.persists = persists;
        assert_eq!(desc.state.startup_sessions(), expected);
    }
}
