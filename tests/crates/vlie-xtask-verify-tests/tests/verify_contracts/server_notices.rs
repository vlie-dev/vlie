// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::path::Path;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_verify::server_notices;

struct Fixture {
    fs: MemoryFileSystem,
    fallback: bool,
    calls: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        let mut fixture = Self {
            fs: MemoryFileSystem::default(),
            fallback: false,
            calls: Vec::new(),
        };
        for name in [
            "tools/third-party/server-notices",
            "grammars/third-party",
            "upstream",
        ] {
            fixture.fs.put_directory(Path::new("repo").join(name));
        }
        fixture.write("grammars/third-party/LICENSE", "grammar license");
        fixture.write("grammars/NOTICE", "grammar notice");
        fixture.write("LICENSE", "workspace license");
        fixture.write("about.toml", r#"accepted = ["MIT"]"#);
        fixture.write(
            "deny.toml",
            "[licenses]\nallow = [\"MIT\"]\nexceptions = []",
        );
        fixture
    }

    fn write(&mut self, name: &str, contents: &str) {
        self.fs.put_file(Path::new("repo").join(name), contents);
    }

    fn generate(&mut self, targets: &[&str], offline: bool) -> anyhow::Result<String> {
        self.calls.clear();
        let root = Path::new("repo");
        let targets = targets
            .iter()
            .map(|target| (*target).to_owned())
            .collect::<Vec<_>>();
        let fallback = self.fallback;
        let calls = &mut self.calls;
        server_notices::generate(root, &self.fs, &targets, offline, |args| {
            calls.push(args.join(" "));
            Ok(match args.first().copied() {
                Some("about") => {
                    let fallback = if fallback { "  SPDX fallback: fixture 1.0.0 MIT\n" } else { "" };
                    format!("  Crate: fixture 1.0.0\n{fallback}")
                }
                Some("metadata") => json!({
                    "packages": [
                        {"id": "workspace", "name": "vlie", "version": "2.0.0"},
                        {"id": "upstream", "name": "fixture", "version": "1.0.0", "manifest_path": root.join("upstream/Cargo.toml")},
                    ],
                    "workspace_members": ["workspace"],
                }).to_string(),
                Some("tree") if args.contains(&"first-target") => "vlie v2.0.0\n".to_owned(),
                Some("tree") if args.contains(&"empty-target") => String::new(),
                Some("tree") if args.contains(&"unknown-target") => "vlie v2.0.0\nghost v3.0.0\n".to_owned(),
                Some("tree") => "fixture v1.0.0\n".to_owned(),
                _ => anyhow::bail!("unexpected notice Cargo arguments: {args:?}"),
            })
        })
    }

    fn rejection(&mut self, target: &str) -> String {
        format!("{:#}", self.generate(&[target], false).unwrap_err())
    }
}

#[test]
fn license_policy_mismatch_fails_before_invoking_cargo() {
    let mut fixture = Fixture::new();
    fixture.write("about.toml", r#"accepted = ["Apache-2.0"]"#);
    assert!(
        fixture
            .rejection("first-target")
            .contains("must match deny.toml")
    );
    assert!(fixture.calls.is_empty());
}

#[test]
fn crate_license_exception_must_match_both_policies() {
    let mut fixture = Fixture::new();
    fixture.write(
        "deny.toml",
        "[licenses]\nallow = [\"MIT\"]\n\
         [[licenses.exceptions]]\ncrate = \"fixture\"\nallow = [\"CDLA-Permissive-2.0\"]",
    );
    assert!(
        fixture
            .rejection("second-target")
            .contains("must match deny.toml")
    );
    assert!(fixture.calls.is_empty());

    fixture.write(
        "about.toml",
        "accepted = [\"MIT\"]\n[fixture]\naccepted = [\"CDLA-Permissive-2.0\"]",
    );
    fixture.write("upstream/LICENSE", "original data license");
    let text = fixture.generate(&["second-target"], true).unwrap();
    assert!(text.contains("original data license"));
}

#[test]
fn malformed_license_policy_fails_before_invoking_cargo() {
    let deny =
        |allow: &str, exceptions: &str| format!("[licenses]\n{allow}\nexceptions = {exceptions}");
    let allow = r#"allow = ["MIT"]"#;
    let cases = [
        // Without its lists, each file would compare as empty and agree.
        ("about.toml", String::new(), "no `accepted` list"),
        (
            "about.toml",
            r#"accepted = "MIT""#.to_owned(),
            "no `accepted` list",
        ),
        (
            "about.toml",
            r#"accepted = ["MIT", 1]"#.to_owned(),
            "not a string",
        ),
        (
            "about.toml",
            "accepted = [\"MIT\"]\n[fixture]\naccepted = [1]".to_owned(),
            "not a string",
        ),
        ("deny.toml", deny("", "[]"), "no `allow` list"),
        (
            "deny.toml",
            deny(r#"allow = ["MIT", 1]"#, "[]"),
            "not a string",
        ),
        (
            "deny.toml",
            "[licenses]\nallow = [\"MIT\"]".to_owned(),
            "exceptions list",
        ),
        (
            "deny.toml",
            deny(allow, r#"[{ allow = ["MIT"] }]"#),
            "no `crate` name",
        ),
        (
            "deny.toml",
            deny(allow, r#"[{ crate = 1, allow = [] }]"#),
            "no `crate` name",
        ),
        (
            "deny.toml",
            deny(allow, r#"["fixture"]"#),
            "no `crate` name",
        ),
        (
            "deny.toml",
            deny(allow, r#"[{ crate = "fixture" }]"#),
            "no `allow` list",
        ),
        (
            "deny.toml",
            deny(allow, r#"[{ crate = "fixture", allow = [1] }]"#),
            "not a string",
        ),
    ];
    for (file, contents, expected) in cases {
        let mut fixture = Fixture::new();
        fixture.write(file, &contents);
        let error = fixture.rejection("first-target");
        assert!(error.contains(expected), "{file}: {contents}: {error}");
        assert!(fixture.calls.is_empty(), "{file}: {contents}");
    }
}

#[test]
fn offline_generation_unions_targets_and_lists_workspace_crates() {
    let mut fixture = Fixture::new();
    let text = fixture
        .generate(&["first-target", "second-target"], true)
        .unwrap();
    for call in [
        "about generate --locked --fail --offline --target first-target --target second-target \
         --config about.toml --manifest-path crates/app/vlied/Cargo.toml tools/server-notices.hbs",
        "tree --locked -p vlied --target first-target -e normal --prefix none --format {p}",
    ] {
        assert!(
            fixture.calls.iter().any(|c| c == call),
            "{:?}",
            fixture.calls
        );
    }
    for expected in [
        "Crate: fixture 1.0.0",
        "Crate: vlie 2.0.0",
        "workspace license",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}

#[test]
fn a_target_whose_crates_are_not_all_known_fails() {
    // `first-target` has crates, and must not stand in for the other's.
    for (target, expected) in [
        ("empty-target", "empty-target"),
        ("unknown-target", "ghost 3.0.0"),
    ] {
        let mut fixture = Fixture::new();
        let error = fixture
            .generate(&["first-target", target], true)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{target}: {error}");
    }
}

#[test]
fn version_specific_supplement_provides_missing_original() {
    let mut fixture = Fixture::new();
    fixture.fallback = true;
    fixture.write(
        "tools/third-party/server-notices/fixture-0.9.0.txt",
        "old upstream license",
    );
    assert!(
        fixture
            .rejection("second-target")
            .contains("missing original license")
    );
    fixture.write(
        "tools/third-party/server-notices/fixture-1.0.0.txt",
        "current upstream license",
    );
    let text = fixture.generate(&["second-target"], false).unwrap();
    assert!(text.contains("current upstream license"), "{text}");
}

#[test]
fn source_file_with_license_name_cannot_supply_license_text() {
    let mut fixture = Fixture::new();
    fixture.fallback = true;
    fixture.write("upstream/license.star", "source program");
    assert!(
        fixture
            .rejection("second-target")
            .contains("missing original license")
    );
    let names = [
        "LICENSE-MIT",
        "license-apache-2.0",
        "LICENSE.md",
        "LICENSE-APACHE.txt",
        "LICENSE-Apache-2.0_WITH_LLVM-exception",
    ];
    for name in names {
        fixture.write(
            &format!("upstream/{name}"),
            &format!("license contents for {name}"),
        );
    }
    let text = fixture.generate(&["second-target"], false).unwrap();
    assert!(!text.contains("source program"), "{text}");
    for name in names {
        assert!(
            text.contains(&format!("license contents for {name}")),
            "{text}"
        );
    }
}

#[test]
fn missing_grammar_notices_fail_generation() {
    let mut fixture = Fixture::new();
    fixture
        .fs
        .remove_file(&Path::new("repo").join("grammars/third-party/LICENSE"))
        .unwrap();
    assert!(
        fixture
            .rejection("first-target")
            .contains("no third-party grammar notices")
    );
}

#[test]
fn plain_text_template_preserves_license_name_punctuation() {
    let template = vlie_xtask_core::workspace::workspace_root()
        .unwrap()
        .join("tools/server-notices.hbs");
    let template = std::fs::read_to_string(template).unwrap();
    assert!(template.contains("{{id}} — {{{name}}}"));
}
