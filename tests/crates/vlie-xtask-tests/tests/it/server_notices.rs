// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use clap::Parser;
use vlie_xtask_verify::server_notices::{self, ServerNoticesArgs};

const CHILD: &str = "VLIE_SERVER_NOTICES_CHILD";
const BEGIN: &str = "VLIE_NOTICES_BEGIN";
const END: &str = "VLIE_NOTICES_END=";

fn public_child() -> bool {
    let Some(arguments) = std::env::var_os(CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: ServerNoticesArgs,
    }
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{BEGIN}").unwrap();
    stdout.flush().unwrap();
    let result = server_notices::run(&Cli::parse_from(arguments).args).unwrap();
    writeln!(stdout, "{END}{}", result == ExitCode::SUCCESS).unwrap();
    true
}

/// A repository and one upstream crate, with a stand-in for Cargo.
struct Fixture {
    directory: tempfile::TempDir,
    fallback: bool,
    calls: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Fixture {
            directory: tempfile::tempdir().unwrap(),
            fallback: false,
            calls: Vec::new(),
        };
        for name in [
            "tools/third-party/server-notices",
            "grammars/third-party",
            "upstream",
            "bin",
        ] {
            std::fs::create_dir_all(fixture.path(name)).unwrap();
        }
        fixture.write("Cargo.toml", "[workspace]\n");
        let cargo = fixture.path(&format!("bin/cargo{}", std::env::consts::EXE_SUFFIX));
        vlie_test_support::copy_executable(crate::test_stub(), cargo).unwrap();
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

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn write(&self, name: &str, contents: &str) {
        std::fs::write(self.path(name), contents).unwrap();
    }

    fn generate(&mut self, targets: &[&str], offline: bool) -> anyhow::Result<String> {
        let mut arguments = vec!["server-notices"];
        if offline {
            arguments.push("--offline");
        }
        for target in targets {
            arguments.extend(["--target", target]);
        }
        let test = std::thread::current();
        let name = test.name().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .current_dir(self.directory.path())
            .env(CHILD, serde_json::to_string(&arguments).unwrap())
            .env("PATH", self.path("bin"))
            .env("VLIE_TEST_STUB_MODE", "server-notices-cargo")
            .env(
                "VLIE_NOTICES_FALLBACK",
                if self.fallback { "true" } else { "false" },
            )
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        self.calls = std::fs::read_to_string(self.path("cargo.calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let body = stdout
            .split_once(&format!(
                "{BEGIN}
"
            ))
            .unwrap()
            .1;
        let (text, result) = body.split_once(END).unwrap();
        if result.lines().next() == Some("true") {
            Ok(text.to_owned())
        } else {
            anyhow::bail!("{stderr}")
        }
    }

    fn rejection(&mut self, target: &str) -> String {
        self.generate(&[target], false).unwrap_err().to_string()
    }
}

#[test]
fn license_policy_mismatch_fails_before_invoking_cargo() {
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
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
    if public_child() {
        return;
    }
    let mut fixture = Fixture::new();
    std::fs::remove_file(fixture.path("grammars/third-party/LICENSE")).unwrap();
    assert!(
        fixture
            .rejection("first-target")
            .contains("no third-party grammar notices")
    );
}

#[test]
fn plain_text_template_preserves_license_name_punctuation() {
    if public_child() {
        return;
    }
    let template = crate::support::repo_root()
        .unwrap()
        .join("tools/server-notices.hbs");
    let template = std::fs::read_to_string(template).unwrap();
    assert!(template.contains("{{id}} — {{{name}}}"));
}
