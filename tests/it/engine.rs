// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The client and its sibling engine: `vlie` runs `vlied --oneshot` only when
//! the two share a `build_id` (`REQ-0762`, `REQ-0768`).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A `vlied` that answers `--build-id` with the text of `answer` beside it,
/// and records any other command line in `ran`. A file `replacement` beside it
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

/// A copy of `vlie` alone in a directory of its own.
fn lone_client() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let client = dir
        .path()
        .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(crate::vlie_bin(), &client).unwrap();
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
fn the_pair_shares_a_build_id_and_version_reports_it() {
    let build_id = build_id();

    let mut version = Command::new(crate::vlie_bin());
    version.args(["version", "--json"]);
    let version: serde_json::Value = serde_json::from_str(&stdout_of(version)).unwrap();

    assert_eq!(version["build_id"], build_id.as_str());
}

#[test]
fn a_lone_client_reports_the_path_it_searched_and_still_answers_for_itself() {
    let (dir, client) = lone_client();

    let output = Command::new(&client)
        .arg("check")
        .arg(dir.path())
        .output()
        .unwrap();
    let engine = searched(&client);
    assert_broken(
        &output,
        &format!("the engine is missing at {}", engine.display()),
    );

    for args in [&["version"][..], &["--help"]] {
        let output = Command::new(&client).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
}

#[test]
fn a_sibling_of_another_build_is_never_run() {
    let (dir, client) = lone_client();
    fake_engine(&client, "0.0.0+other.debug.store1");

    let output = Command::new(&client)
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
    std::fs::copy(&engine, dir.path().join("replacement")).unwrap();

    let output = Command::new(&client)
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
