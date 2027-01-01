// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for what a release run hands to Apple, GitHub, and npm,
//! with stand-ins for their tools.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::Result;
use serde_json::{Value, json};
use vlie_test_support::write_executable;

use crate::support::prepend_path;

/// The lines that a stand-in wrote, or none when it never ran.
fn lines(log: &Path) -> Result<Vec<String>> {
    if !log.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(log)?;
    Ok(text.lines().map(str::to_owned).collect())
}

/// Each tool logs its name and arguments, and fails when `$FAILS` starts them.
const APPLE_TOOL: &str = r#"#!/bin/sh
call="$(basename "$0") $*"
echo "$call" >> "$LOG"
if [ -n "$FAILS" ]; then
  case "$call" in "$FAILS"*) exit 1 ;; esac
fi
case "$call" in
  "openssl rand"*) echo secret ;;
  "security list-keychains -d user") echo '    "/k/login.keychain-db"' ;;
  "security find-identity"*) echo '  1) ABC "Developer ID Application: Vlie (TEAM)"' ;;
  "xcrun notarytool submit"*) echo '{"status": "Accepted", "id": "7"}' ;;
esac
"#;

/// Signs a pair, and returns the result with the calls of Apple's tools.
fn sign(fails: &str, certificate: &str) -> Result<(Output, Vec<String>, bool)> {
    let dir = tempfile::tempdir()?;
    let [bin, pair] = ["bin", "pair"].map(|name| dir.path().join(name));
    fs::create_dir(&bin)?;
    fs::create_dir(&pair)?;
    for tool in ["openssl", "security", "codesign", "ditto", "xcrun"] {
        write_executable(bin.join(tool), APPLE_TOOL)?;
    }
    for name in ["vlie", "vlied"] {
        fs::write(pair.join(name), name)?;
    }
    let log = dir.path().join("log");
    let output = Command::new(crate::xtask())
        .args(["release", "sign-macos", "darwin-arm64"])
        .arg(&pair)
        .env("PATH", prepend_path(&bin)?)
        .env("LOG", &log)
        .env("FAILS", fails)
        .env("APPLE_CERTIFICATE_P12", certificate)
        .env("APPLE_CERTIFICATE_PASSWORD", "password")
        .env("APPLE_TEAM_ID", "TEAM")
        .env("APPLE_ID", "account")
        .env("APPLE_APP_PASSWORD", "password")
        .output()?;
    Ok((output, lines(&log)?, pair.join("signing").exists()))
}

const RESTORE: &str = "security list-keychains -d user -s /k/login.keychain-db";

fn deletes(call: &str) -> bool {
    call.starts_with("security delete-keychain ") && call.ends_with("/vlie-signing.keychain-db")
}

#[test]
fn the_signing_keychain_is_deleted_when_any_step_of_the_signing_fails() -> Result<()> {
    const CERTIFICATE: &str = "Y2VydA==";
    for (fails, certificate) in [
        ("security set-keychain-settings", CERTIFICATE),
        ("security unlock-keychain", CERTIFICATE),
        ("", "not Base64!"),
        ("security import", CERTIFICATE),
        ("security set-key-partition-list", CERTIFICATE),
        ("security list-keychains -d user -s", CERTIFICATE),
        ("security find-identity", CERTIFICATE),
        ("codesign --force", CERTIFICATE),
        ("codesign --verify", CERTIFICATE),
    ] {
        let (output, calls, recorded) = sign(fails, certificate)?;
        assert_eq!(output.status.code(), Some(1), "{fails}: {calls:?}");
        assert!(!recorded, "{fails}: a pair that isn't signed has no record");
        let [.., restore, delete] = calls.as_slice() else {
            panic!("{fails}: {calls:?}");
        };
        assert_eq!(restore, RESTORE, "{fails}");
        assert!(deletes(delete), "{fails}: {delete}");
    }

    // Before there is a keychain, nothing is deleted or restored.
    let (output, calls, _) = sign("security create-keychain", CERTIFICATE)?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        calls
            .last()
            .is_some_and(|call| call.starts_with("security create-keychain"))
    );

    let (output, calls, recorded) = sign("", CERTIFICATE)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && recorded, "{stderr}");
    let deleted = calls.iter().position(|call| deletes(call));
    let sent = calls.iter().position(|call| call.starts_with("ditto "));
    assert!(deleted.is_some() && deleted < sent, "{calls:?}");
    Ok(())
}

const GH: &str = r#"#!/bin/sh
echo "$*" >> "$LOG"
case "$*" in
  *"/releases?per_page=100") printf '%s' "$RELEASES" ;;
  *"--method DELETE"*) [ -z "$REFUSES" ] || { echo "gh: Forbidden (HTTP 403)" >&2; exit 1; } ;;
esac
"#;

/// Runs `release publish-draft` on a run with the assets `a.zip` and
/// `build-info.json` and its figures, and returns the calls of `gh`.
fn draft(releases: &Value, refuses: &str) -> Result<(Output, Vec<String>)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for folder in ["bin", "dist", "tools", "verified"] {
        fs::create_dir(root.join(folder))?;
    }
    let info = json!({"build_id": "1.2.3+1.gabc", "signing": {}});
    for (name, text) in [
        ("Cargo.toml", "[workspace]\n"),
        ("CHANGELOG.md", "## [1.2.3] - 2026-12-31\n\nChanges.\n"),
        ("dist/a.zip", "a"),
        ("dist/build-info.json", &info.to_string()),
        ("perf-snapshot.json", "{}"),
        ("verified/darwin-x64.txt", "darwin-x64 verified\n"),
    ] {
        fs::write(root.join(name), text)?;
    }
    write_executable(root.join("bin/gh"), GH)?;
    write_executable(root.join("tools/verify-release.sh"), "#!/bin/sh\n")?;
    let log = root.join("log");
    let output = Command::new(crate::xtask())
        .args(["release", "publish-draft", "1.2.3", "dist"])
        .args([
            "--snapshot",
            "perf-snapshot.json",
            "--verification",
            "verified",
        ])
        .current_dir(root)
        .env("PATH", prepend_path(&root.join("bin"))?)
        .env("LOG", &log)
        .env("RELEASES", releases.to_string())
        .env("REFUSES", refuses)
        .env("GITHUB_REPOSITORY", "o/r")
        .env("GITHUB_REF_NAME", "v1.2.3")
        .env("GITHUB_SERVER_URL", "https://github.example")
        .env("GITHUB_RUN_ID", "22")
        .env("VERIFY_RESULT", "success")
        .env("PREP_RUN_ID", "11")
        .output()?;
    Ok((output, lines(&log)?))
}

#[test]
fn a_retried_draft_loses_the_assets_that_the_run_does_not_have() -> Result<()> {
    let release = |draft: bool| {
        json!([[{"tag_name": "v1.2.3", "draft": draft, "assets": [
            {"id": 1, "name": "a.zip"},
            {"id": 2, "name": "old.zip"},
            {"id": 3, "name": "perf-snapshot.json"},
            {"id": 4, "name": "older.zip"},
        ]}]])
    };
    let list = "api --method GET --paginate --slurp repos/o/r/releases?per_page=100";
    let delete = |id: u32| format!("api --method DELETE repos/o/r/releases/assets/{id}");

    let (output, calls) = draft(&release(true), "")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(calls[..3], [list.to_owned(), delete(2), delete(4)]);
    assert_eq!(
        calls[3],
        "release upload v1.2.3 --repo o/r --clobber dist/a.zip dist/build-info.json perf-snapshot.json"
    );
    assert!(calls[4].starts_with("release edit v1.2.3 "), "{calls:?}");
    assert!(
        calls[5].starts_with("release download v1.2.3 "),
        "{calls:?}"
    );
    assert_eq!(calls.len(), 6, "{calls:?}");

    // A draft that keeps an asset of another run is not completed.
    let (output, calls) = draft(&release(true), "1")?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(calls, [list.to_owned(), delete(2)]);

    let (output, calls) = draft(&release(false), "")?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("already published"));
    assert_eq!(calls, [list]);

    let (output, calls) = draft(&json!([[]]), "")?;
    assert!(output.status.success());
    assert!(calls[1].starts_with("release create v1.2.3 "), "{calls:?}");
    Ok(())
}

/// `npm` for a published version. The first `install` and the first `pack`
/// fail and leave a file, and each needs an empty folder.
const NPM: &str = r#"#!/bin/sh
echo "$1" >> "$LOG"
attempt=$(grep -c "^$1\$" "$LOG")
case "$1" in
  view) echo 1.2.3; exit ;;
  install) folder=$3 ;;
  pack) folder=$5 ;;
  *) echo "unexpected call: $*" >&2; exit 1 ;;
esac
if [ -n "$(ls -A "$folder")" ]; then echo "$folder is not empty" >&2; exit 1; fi
echo cut > "$folder/coc-vlie-1.2.3.tgz"
[ "$attempt" -gt 1 ] || exit 1
[ "$1" != pack ] || { printf '%s' "$SERVED" > "$folder/coc-vlie-1.2.3.tgz"; echo coc-vlie-1.2.3.tgz; }
"#;

#[test]
fn the_registry_gets_time_to_serve_the_package_with_a_fresh_folder_each() -> Result<()> {
    for (served, succeeds) in [("tested", true), ("other", false)] {
        let dir = tempfile::tempdir()?;
        let bin = dir.path().join("bin");
        fs::create_dir(&bin)?;
        write_executable(bin.join("npm"), NPM)?;
        let tarball = dir.path().join("coc-vlie-1.2.3.tgz");
        fs::write(&tarball, "tested")?;
        let log = dir.path().join("log");
        let output = Command::new(crate::xtask())
            .args(["release", "publish-npm", "1.2.3"])
            .arg(&tarball)
            .args(["--retry-seconds", "0"])
            .env("PATH", prepend_path(&bin)?)
            .env("LOG", &log)
            .env("SERVED", served)
            .output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), succeeds, "{stderr}");
        assert_eq!(
            stderr.contains("differs from the tested tarball"),
            !succeeds,
            "{stderr}"
        );
        // Another file is no reason to ask again.
        assert_eq!(lines(&log)?, ["view", "install", "install", "pack", "pack"]);
    }
    Ok(())
}
