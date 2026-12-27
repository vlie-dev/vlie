// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The client and its sibling engine: `vlie` runs `vlied --oneshot` only when
//! the two share a `build_id` (`REQ-0762`, `REQ-0768`).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A `vlied` that answers `--build-id` from `answer` and `--editor-protocol`
/// from `probe`, and records other commands in `ran`. A file `replacement` beside it
/// takes its place as soon as it has answered, as an installer running between
/// the client's two starts of the engine would.
const FAKE_ENGINE: &str = r#"
fn main() {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--build-id"] {
        println!("{}", std::fs::read_to_string(dir.join("answer")).unwrap());
        let replacement = dir.join("replacement");
        if replacement.exists() {
            std::fs::rename(&exe, dir.join("replaced")).unwrap();
            std::fs::rename(replacement, &exe).unwrap();
        }
        return;
    }
    if args == ["--editor-protocol"] {
        println!("{}", std::fs::read_to_string(dir.join("probe")).unwrap());
        if dir.join("probe-failed").exists() {
            std::process::exit(2);
        }
        return;
    }
    std::fs::write(dir.join("ran"), args.join("\n")).unwrap();
}
"#;

fn stdout_of(mut command: Command) -> String {
    let output = command.output().expect("the binary runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn build_id() -> String {
    let mut engine = Command::new(crate::vlied_beside(&crate::vlie_bin()));
    engine.arg("--build-id");
    stdout_of(engine)
}

/// Copies the executable `from` to `to`, ready to run.
///
/// On Unix another process writes the copy. A process that another test's
/// thread starts holds this one's open files until it runs its program, and an
/// executable that is still open for writing can't run (`ETXTBSY`).
fn copy_executable(from: &Path, to: &Path) {
    #[cfg(unix)]
    {
        let copied = Command::new("cp").arg(from).arg(to).output().unwrap();
        assert!(copied.status.success(), "{copied:?}");
    }
    #[cfg(windows)]
    std::fs::copy(from, to).unwrap();
}

/// A copy of `vlie` alone in a directory of its own.
fn lone_client() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let client = dir
        .path()
        .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
    copy_executable(crate::vlie_bin().as_ref(), &client);
    (dir, client)
}

/// Where `client` looks for its engine: beside the file a link leads to on
/// Unix.
fn searched(client: &Path) -> PathBuf {
    #[cfg(unix)]
    let client = client.canonicalize().unwrap();
    crate::vlied_beside(&client.to_string_lossy())
}

/// Builds [`FAKE_ENGINE`] beside `client`, answering `--build-id` with
/// `answer`.
///
/// `rustc` runs in the client's directory. In the repository, `rustup` would
/// read `rust-toolchain.toml` and install the toolchain it names where only
/// another one is present, as on a CI test shard, and tests that install it at
/// the same time break each other's download.
fn fake_engine(client: &Path, answer: &str) -> PathBuf {
    let dir = client.parent().unwrap();
    let source = dir.join("fake.rs");
    std::fs::write(&source, FAKE_ENGINE).unwrap();
    std::fs::write(dir.join("answer"), answer).unwrap();
    let engine = crate::vlied_beside(&client.to_string_lossy());
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(rustc)
        .args(["--edition", "2024", "-o"])
        .arg(&engine)
        .arg(&source)
        .current_dir(dir)
        .output()
        .expect("rustc runs");
    assert!(built.status.success(), "{built:?}");
    engine
}

fn assert_broken(output: &Output, reason: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "vlie: broken installation: {reason}\n\
             Install vlie and vlied from the same build into one directory.\n"
        )
    );
}

#[test]
fn a_stale_test_engine_is_refreshed_once() {
    let dir = tempfile::tempdir().unwrap();
    let client = dir
        .path()
        .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
    let engine = fake_engine(&client, "old-build");
    crate::engine_fixture::ensure_matching_engine(&engine, || {
        std::fs::write(dir.path().join("answer"), vlie::BUILD_ID).unwrap();
    });
    crate::engine_fixture::ensure_matching_engine(&engine, || {
        panic!("a matching engine must not be rebuilt");
    });
}

#[test]
fn the_pair_shares_a_build_id_and_editor_protocol() {
    let build_id = build_id();

    let mut version = crate::vlie_command();
    version.args(["version", "--json"]);
    let version: serde_json::Value = serde_json::from_str(&stdout_of(version)).unwrap();

    assert_eq!(version["build_id"], build_id.as_str());
    let mut engine = Command::new(crate::vlied_beside(&crate::vlie_bin()));
    engine.arg("--editor-protocol");
    let probe: serde_json::Value = serde_json::from_str(&stdout_of(engine)).unwrap();
    assert!(probe["editor_protocol"].as_u64().is_some());
    assert_eq!(version["editor_protocol"], probe["editor_protocol"]);
    assert_eq!(version["editor_features"], probe["editor_features"]);
    assert!(version["daemon_state"].is_string());
}

/// REQ-3681: the client validates the build, protocol and every feature list.
#[test]
fn editor_protocol_rejects_malformed_or_mismatched_probes() {
    use serde_json::{Value, json};

    let (dir, client) = lone_client();
    let build = build_id();
    fake_engine(&client, &build);
    let mut engine = Command::new(crate::vlied_beside(&crate::vlie_bin()));
    engine.arg("--editor-protocol");
    let valid: Value = serde_json::from_str(&stdout_of(engine)).unwrap();
    let version = |response: &str| {
        std::fs::write(dir.path().join("probe"), response).unwrap();
        let mut command = crate::without_daemon(&client);
        command.args(["version", "--json"]);
        serde_json::from_str::<Value>(&stdout_of(command)).unwrap()
    };
    let assert_invalid = |response: &str| {
        let result = version(response);
        assert!(result["editor_protocol"].is_null(), "{response}: {result}");
        assert!(result["editor_features"].is_null(), "{response}: {result}");
    };
    let result = version(&valid.to_string());
    assert_eq!(result["editor_protocol"], valid["editor_protocol"]);
    assert_eq!(result["editor_features"], valid["editor_features"]);

    for field in ["build_id", "editor_protocol", "editor_features"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert_invalid(&missing.to_string());
    }
    let mut missing_version = valid.clone();
    missing_version["editor_features"]
        .as_object_mut()
        .unwrap()
        .remove("protocol");
    assert_invalid(&missing_version.to_string());
    for (field, value) in [
        ("build_id", json!("another build")),
        ("editor_protocol", json!(0)),
        ("editor_protocol", json!("1")),
        (
            "editor_protocol",
            json!(valid["editor_protocol"].as_u64().unwrap() + 1),
        ),
        (
            "editor_features",
            json!({"protocol": valid["editor_protocol"]}),
        ),
        ("editor_features", json!(null)),
        ("editor_features", json!([])),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert_invalid(&invalid.to_string());
    }
    for key in [
        "requests",
        "serverRequests",
        "notifications",
        "commands",
        "settings",
        "initializationOptions",
        "uriSchemes",
    ] {
        let mut missing = valid.clone();
        missing["editor_features"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert_invalid(&missing.to_string());
        for malformed in [json!(null), json!("not a list"), json!([1]), json!([""])] {
            let mut invalid = valid.clone();
            invalid["editor_features"][key] = malformed;
            assert_invalid(&invalid.to_string());
        }
    }
    for protocol in [json!(0), json!(-1), json!(1.5), json!(u64::MAX)] {
        let mut invalid = valid.clone();
        invalid["editor_features"]["protocol"] = protocol.clone();
        invalid["editor_protocol"] = protocol;
        assert_invalid(&invalid.to_string());
    }
    assert_invalid("invalid JSON");
    std::fs::write(dir.path().join("probe-failed"), "").unwrap();
    assert_invalid(&valid.to_string());
}

#[test]
fn a_lone_client_reports_the_path_it_searched_and_still_answers_for_itself() {
    let (dir, client) = lone_client();

    let output = crate::without_daemon(&client)
        .args(["check", "--project"])
        .arg(dir.path())
        .output()
        .unwrap();
    let engine = searched(&client);
    assert_broken(
        &output,
        &format!("the engine is missing at {}", engine.display()),
    );

    let mut version = crate::without_daemon(&client);
    version.args(["version", "--json"]);
    let version: serde_json::Value = serde_json::from_str(&stdout_of(version)).unwrap();
    assert!(version["editor_protocol"].is_null());
    assert!(version["editor_features"].is_null());

    for args in [&["version"][..], &["--help"]] {
        let output = crate::without_daemon(&client).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
}

#[test]
fn a_sibling_of_another_build_is_never_run() {
    let (dir, client) = lone_client();
    fake_engine(&client, "0.0.0+other.debug.store1");

    let output = crate::without_daemon(&client)
        .arg("check")
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert_broken(
        &output,
        &format!(
            "the engine at {} is build 0.0.0+other.debug.store1, and vlie is build {}",
            searched(&client).display(),
            build_id()
        ),
    );
    assert!(!dir.path().join("ran").exists(), "the engine ran a command");
}

/// REQ-0768: the engine put in place after the probe still hears which build
/// started it, so it can refuse; `vlied`'s own tests show that it does.
#[test]
fn an_engine_replaced_after_the_probe_is_told_the_clients_build() {
    let (dir, client) = lone_client();
    let engine = fake_engine(&client, &build_id());
    copy_executable(&engine, &dir.path().join("replacement"));

    let output = crate::without_daemon(&client)
        .arg("check")
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(dir.path().join("replaced").exists(), "nothing was replaced");
    let ran = std::fs::read_to_string(dir.path().join("ran")).unwrap();
    let args: Vec<&str> = ran.lines().collect();
    assert_eq!(args.first(), Some(&"--oneshot"), "{ran}");
    let stated = format!("--client-build-id={}", build_id());
    assert!(args.contains(&stated.as_str()), "{ran}");
    assert_eq!(args.last(), Some(&"check"), "{ran}");
}

/// REQ-0768: a daemon that already runs vouches for its own engine only. The
/// engine beside the client is still checked before any call, and one of the
/// right build is the one the daemon runs for that client.
#[test]
fn a_running_daemon_runs_the_engine_beside_its_client_and_only_of_its_build() {
    let home = crate::daemon::Home::new();
    let workspace = tempfile::tempdir().unwrap();
    let check = |client: &Path| {
        home.configured(client)
            .arg("check")
            .current_dir(workspace.path())
            .output()
            .unwrap()
    };
    assert!(check(Path::new(&crate::vlie_bin())).status.success());
    assert_eq!(home.answered(), 1, "{}", home.log());

    let (dir, client) = lone_client();
    fake_engine(&client, "0.0.0+other.debug.store1");
    assert_broken(
        &check(&client),
        &format!(
            "the engine at {} is build 0.0.0+other.debug.store1, and vlie is build {}",
            searched(&client).display(),
            build_id()
        ),
    );
    assert!(!dir.path().join("ran").exists());
    assert_eq!(home.answered(), 1, "{}", home.log());

    std::fs::write(dir.path().join("answer"), build_id()).unwrap();
    let output = check(&client);
    assert!(output.status.success(), "{output:?}");
    let ran = std::fs::read_to_string(dir.path().join("ran")).unwrap();
    assert!(ran.starts_with("--oneshot\n"), "{ran}");
    assert_eq!(home.answered(), 2, "{}", home.log());
    home.only_daemon();
}
