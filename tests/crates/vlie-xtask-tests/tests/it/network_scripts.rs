// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of `tools/attempt.sh` and `tools/download.sh`, which bound every
//! download of the workflows, and of the scripts that install packages.

#![cfg(unix)]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context as _, Result};
use regex::Regex;
use serde_json::Value;
use vlie_test_support::{copy_executable, write_executable};

use crate::support::{prepend_path, repo_root, sha256_hex, tools_dir, workflow};

/// Runs `script` through `tools/attempt.sh` with a limit of `limit` seconds.
fn attempt(directory: &Path, limit: u32, script: &str) -> Result<Output> {
    Ok(Command::new(tools_dir()?.join("attempt.sh"))
        .args(["the tool", "bash", "-c", script])
        .current_dir(directory)
        .env("ATTEMPT_LIMIT", limit.to_string())
        .env("ATTEMPTS", "2")
        .env("ATTEMPT_PAUSE", "0")
        .output()?)
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_failed_command_is_tried_again_and_its_time_is_logged() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let output = attempt(
        directory.path(),
        30,
        "mkdir tried 2>/dev/null && exit 7; exit 0",
    )?;
    let log = text(&output);
    assert!(output.status.success(), "{log}");
    assert!(
        log.contains("the tool: failed with status 7 after"),
        "{log}"
    );
    assert!(log.contains("the tool: attempt 2 of 2"), "{log}");
    assert!(log.contains("the tool: done in"), "{log}");
    Ok(())
}

#[test]
fn the_last_failure_names_the_download_and_keeps_its_status() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let output = attempt(directory.path(), 30, "echo x >> tried; exit 7")?;
    assert_eq!(output.status.code(), Some(7));
    assert!(text(&output).contains("::error::the tool: all 2 attempts failed"));
    assert_eq!(
        fs::read_to_string(directory.path().join("tried"))?,
        "x\nx\n"
    );
    Ok(())
}

/// A download often runs in a child, which the limit must stop as well: else it
/// goes on writing while the next attempt runs.
#[test]
fn a_command_past_the_limit_is_stopped_with_its_children() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let output = attempt(
        directory.path(),
        1,
        "(while [ ! -f release ]; do sleep 0.05; done; echo late > late) & echo $! >> children; wait",
    )?;
    assert!(!output.status.success());
    assert!(text(&output).contains("the tool: stopped after"));
    let children = fs::read_to_string(directory.path().join("children"))?;
    assert_eq!(children.lines().count(), 2);
    for pid in children.lines() {
        let process = Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()?;
        let state = String::from_utf8_lossy(&process.stdout);
        assert!(
            !process.status.success() || state.trim_start().starts_with('Z'),
            "child {pid}: {state}"
        );
    }
    fs::write(directory.path().join("release"), "release")?;
    assert!(!directory.path().join("late").exists());
    Ok(())
}

/// The default watchdog retries with a finite per-attempt limit.
#[test]
fn the_default_watchdog_has_three_bounded_attempts() -> Result<()> {
    let script = fs::read_to_string(tools_dir()?.join("attempt.sh"))?;
    let default = |name: &str| -> u32 {
        let (_, rest) = script.split_once(&format!("${{{name}:-")).expect(name);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().expect("a number")
    };
    assert_eq!(default("ATTEMPTS"), 3);
    assert!(default("ATTEMPT_LIMIT") > 0);
    assert!(default("ATTEMPT_PAUSE") > 0);
    Ok(())
}

#[test]
fn a_download_asks_the_next_address_and_keeps_only_the_right_file() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    fs::write(root.join("good"), "content")?;
    fs::write(root.join("other"), "tampered")?;
    let sum = sha256_hex(&root.join("good"))?;
    let address = |name: &str| format!("file://{}", root.join(name).display());
    let download = |sum: &str, target: &str, addresses: &[&str]| -> Result<Output> {
        Ok(Command::new(tools_dir()?.join("download.sh"))
            .args(["the file", sum])
            .arg(root.join(target))
            .args(addresses.iter().map(|name| address(name)))
            .env("ATTEMPTS", "1")
            .output()?)
    };
    let output = download(&sum, "kept", &["missing", "other", "good"])?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(fs::read_to_string(root.join("kept"))?, "content");

    let output = download(&sum, "refused", &["other"])?;
    assert!(!output.status.success());
    assert!(text(&output).contains("::error::the file"));
    for name in ["refused", "refused.part"] {
        assert!(!root.join(name).exists(), "{name}");
    }
    Ok(())
}

/// curl takes a limit of 0 for none.
#[test]
fn every_address_of_a_download_has_a_time_limit() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    write_executable(
        root.join("curl"),
        "#!/bin/sh\nwhile [ \"$1\" != --max-time ]; do shift; done\necho \"$2\" >> \"$LOG\"\nexit 1\n",
    )?;
    for (limit, addresses, expected) in [("2", 3, "1"), ("170", 2, "85")] {
        let log = root.join(limit);
        let output = Command::new(tools_dir()?.join("download.sh"))
            .args(["the file", &"0".repeat(64)])
            .arg(root.join("target"))
            .args(vec!["https://example.invalid/file"; addresses])
            .env("PATH", prepend_path(root)?)
            .env("LOG", &log)
            .env("ATTEMPT_LIMIT", limit)
            .env("ATTEMPTS", "1")
            .output()?;
        assert!(!output.status.success());
        let limits = fs::read_to_string(&log)?;
        assert_eq!(limits, format!("{expected}\n").repeat(addresses));
    }
    Ok(())
}

#[test]
fn a_checksum_counts_in_either_case() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("file");
    fs::write(&file, "content")?;
    let kept = directory.path().join("kept");
    let output = Command::new(tools_dir()?.join("download.sh"))
        .args(["the file", &sha256_hex(&file)?.to_uppercase()])
        .arg(&kept)
        .arg(format!("file://{}", file.display()))
        .env("ATTEMPTS", "1")
        .output()?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(fs::read_to_string(kept)?, "content");
    Ok(())
}

/// The packages are installed together, and only when all have the checksums.
#[test]
fn packages_are_installed_from_checked_files_alone() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let log = root.join("log");
    write_executable(root.join("sudo"), "#!/bin/sh\nexec \"$@\"\n")?;
    write_executable(
        root.join("dpkg"),
        "#!/bin/sh\necho \"$1\" >> \"$LOG\"\nshift\nfor file; do echo \"${file##*/} $(cat \"$file\")\" >> \"$LOG\"; done\n",
    )?;
    write_executable(
        root.join("apt-get"),
        "#!/bin/sh\necho \"apt-get $*\" >> \"$LOG\"\n",
    )?;
    let mut arguments = Vec::new();
    for name in ["first", "second"] {
        let file = root.join(format!("{name}_1.0_all.deb"));
        fs::write(&file, format!("the {name}"))?;
        arguments.push(name.to_owned());
        arguments.push(sha256_hex(&file)?);
        arguments.push(format!("file://{}", file.display()));
    }
    let install = |arguments: &[String]| -> Result<Output> {
        Ok(Command::new(tools_dir()?.join("install-packages.sh"))
            .args(arguments)
            .env("PATH", prepend_path(root)?)
            .env("LOG", &log)
            .env("ATTEMPTS", "1")
            .output()?)
    };
    let output = install(&arguments)?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        fs::read_to_string(&log)?,
        "--install\nfirst.deb the first\nsecond.deb the second\n"
    );

    fs::remove_file(&log)?;
    assert_eq!(install(&arguments[..5])?.status.code(), Some(2));
    assert_eq!(install(&[])?.status.code(), Some(2));
    arguments[4] = "0".repeat(64);
    assert!(!install(&arguments)?.status.success());
    assert!(
        !log.exists(),
        "a package with another checksum is installed"
    );
    Ok(())
}

/// The checked archives take the place of what the SDK has, and the rest of it
/// stays. A failed download leaves the old package.
#[test]
fn an_android_package_replaces_the_one_in_the_sdk() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let script = root.join("install-android-sdk.sh");
    copy_executable(tools_dir()?.join("install-android-sdk.sh"), &script)?;
    write_executable(
        root.join("download.sh"),
        "#!/bin/sh\ncase \"$1\" in *\"$REFUSED\"*) exit 1 ;; esac\necho \"$2 $4\" >> \"$LOG\"\necho \"${3##*/}\" > \"$3\"\n",
    )?;
    // An archive holds one folder, whose name isn't that of the package.
    write_executable(
        root.join("unzip"),
        "#!/bin/sh\nmkdir \"$4/android-16\"\ncp \"$2\" \"$4/android-16/new\"\n",
    )?;
    let sdk = root.join("sdk");
    let packages = [
        ("platforms/android-36", "platform-36_r02.zip"),
        ("build-tools/36.0.0", "build-tools_r36_linux.zip"),
    ];
    fs::create_dir_all(sdk.join("platform-tools"))?;
    fs::create_dir_all(sdk.join(packages[0].0))?;
    fs::write(sdk.join(packages[0].0).join("old"), "")?;
    let log = root.join("log");
    let install = |sdk: &Path, refused: &str| -> Result<Output> {
        Ok(Command::new(&script)
            .arg(sdk)
            .env("PATH", prepend_path(root)?)
            .env("LOG", &log)
            .env("REFUSED", refused)
            .output()?)
    };
    assert!(!install(&sdk, "platforms")?.status.success());
    assert!(sdk.join(packages[0].0).join("old").is_file());

    let output = install(&sdk, "nothing")?;
    assert!(output.status.success(), "{}", text(&output));
    for (package, file) in packages {
        let new = fs::read_to_string(sdk.join(package).join("new"))?;
        assert_eq!(new.trim(), file);
        assert_eq!(fs::read_dir(sdk.join(package))?.count(), 1, "{package}");
    }
    assert!(sdk.join("platform-tools").is_dir());
    let pinned =
        Regex::new(r"^(?:[0-9a-f]{64} https://dl\.google\.com/android/repository/\S+\.zip\n){2}$")?;
    let log = fs::read_to_string(&log)?;
    assert!(pinned.is_match(&log), "{log}");
    assert_eq!(
        install(&root.join("absent"), "nothing")?.status.code(),
        Some(2)
    );
    Ok(())
}

/// The name and the architecture of the Ubuntu release behind a runner's label.
fn ubuntu(runner: &str) -> Result<(&'static str, &'static str)> {
    let (release, arch) = match runner.strip_suffix("-arm") {
        Some(release) => (release, "arm64"),
        None => (runner, "amd64"),
    };
    let codename = match release {
        "ubuntu-22.04" => "jammy",
        "ubuntu-24.04" => "noble",
        _ => anyhow::bail!("{runner} names no known release of Ubuntu"),
    };
    Ok((codename, arch))
}

/// The packages that `script` names on that release: name, checksum, address.
fn named_packages(script: &str, codename: &str, arch: &str) -> Result<Vec<Vec<String>>> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    copy_executable(tools_dir()?.join(script), root.join(script))?;
    let stub =
        |name: &str, body: &str| write_executable(root.join(name), format!("#!/bin/sh\n{body}\n"));
    stub(
        "install-packages.sh",
        r#"printf '%s %s %s\n' "$@" > "$LOG""#,
    )?;
    stub("lsb_release", &format!("echo {codename}"))?;
    stub("dpkg", &format!("echo {arch}"))?;
    let log = root.join("log");
    // The script then looks for programs that nothing has installed here.
    let output = Command::new(root.join(script))
        .env("PATH", prepend_path(root)?)
        .env("LOG", &log)
        .env("GITHUB_ENV", root.join("environment"))
        .output()?;
    let packages = fs::read_to_string(&log)
        .with_context(|| format!("{script} on {codename} {arch}: {}", text(&output)))?;
    let words = |line: &str| line.split(' ').map(str::to_owned).collect();
    Ok(packages.lines().map(words).collect())
}

/// Checks that `script` names `expected` by their checksums on each of the
/// runners, and pins nothing that no runner needs.
fn pins_every_runner(
    script: &str,
    runners: &[String],
    host: &str,
    expected: &[&str],
) -> Result<()> {
    let checksum = Regex::new("^[0-9a-f]{64}$")?;
    let mut needed = BTreeSet::new();
    let mut checksums = BTreeSet::new();
    for runner in runners {
        let (codename, arch) = ubuntu(runner)?;
        if !needed.insert(format!("{codename}-{arch}")) {
            continue;
        }
        let packages = named_packages(script, codename, arch)?;
        let names: Vec<_> = packages.iter().map(|package| package[0].as_str()).collect();
        assert_eq!(names, expected, "{script} on {runner}");
        for package in &packages {
            let [name, sum, address] = &package[..] else {
                panic!("{script} on {runner}: {package:?}");
            };
            assert!(checksum.is_match(sum), "{script} on {runner}: {package:?}");
            assert!(
                checksums.insert(sum.clone()),
                "{name} on {runner} repeats {sum}"
            );
            assert!(address.starts_with(host), "{address}");
            let file = address.rsplit('/').next().context("a file")?;
            assert!(file.starts_with(&format!("{name}_")), "{address}");
            assert!(file.ends_with(&format!("_{arch}.deb")), "{address}");
        }
    }
    let source = fs::read_to_string(tools_dir()?.join(script))?;
    let case = Regex::new(r"(?m)^  ([a-z]+-[a-z0-9]+)\)$")?;
    let pinned: BTreeSet<_> = case
        .captures_iter(&source)
        .map(|case| case[1].to_owned())
        .collect();
    assert_eq!(pinned, needed, "{script}");
    Ok(())
}

#[test]
fn the_packages_of_every_release_runner_are_pinned_by_checksum() -> Result<()> {
    let build: Value = oneyaml::from_str(&workflow("release-build")?)?;
    let job = &build["jobs"]["build"];
    let rows = job["strategy"]["matrix"]["include"]
        .as_array()
        .context("the matrix")?;
    let steps = job["steps"].as_array().context("the steps")?;
    let bolt = steps
        .iter()
        .find(|step| step["run"] == "tools/install-bolt.sh")
        .context("the step that installs BOLT")?;
    assert_eq!(bolt["if"], "inputs.bolt && matrix.bolt");
    let runners = |runs: &dyn Fn(&Value) -> bool| -> Vec<String> {
        rows.iter()
            .filter(|row| runs(row))
            .filter_map(|row| row["runner"].as_str().map(str::to_owned))
            .collect()
    };
    pins_every_runner(
        "install-bolt.sh",
        &runners(&|row| row["bolt"] == true),
        "https://apt.llvm.org/",
        &["bolt-20", "libbolt-20-dev"],
    )?;
    pins_every_runner(
        "install-musl.sh",
        &runners(&|row| {
            row["target"]
                .as_str()
                .is_some_and(|target| target.ends_with("-musl"))
        }),
        "https://launchpad.net/ubuntu/",
        &["musl", "musl-dev", "musl-tools"],
    )
}

/// A package that apt fetches by its name has whatever version the archive
/// holds that day. The package under test, in its container, is a file.
#[test]
fn no_release_step_installs_a_package_by_its_name() -> Result<()> {
    let root = repo_root()?;
    let mut files = Vec::new();
    for directory in [".github/workflows", "tools"] {
        for entry in fs::read_dir(root.join(directory))? {
            files.push(entry?.path());
        }
    }
    files.retain(|file| {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        (name.starts_with("release") && name.ends_with(".yml"))
            || name == "first-use.yml"
            || name.ends_with(".sh")
    });
    for entry in fs::read_dir(root.join(".github/actions"))? {
        files.push(entry?.path().join("action.yml"));
    }
    assert!(files.len() > 15, "only {} files", files.len());
    let installs = Regex::new(
        r"\b(?:apt|apt-get|dnf|yum|apk|brew|choco|winget|pipx?|snap) (?:-\S+ )*(?:install|add)\b",
    )?;
    for file in files {
        for line in fs::read_to_string(&file)?.lines() {
            if line.trim_start().starts_with('#') || !installs.is_match(line) {
                continue;
            }
            let own = file.ends_with("check-linux-package.sh") && line.contains("\"$1\"");
            assert!(own, "{}: {line}", file.display());
        }
    }
    Ok(())
}
