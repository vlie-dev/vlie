// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of `tools/attempt.sh` and `tools/download.sh`, which bound every
//! download of the workflows.

#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::support::{sha256_hex, tools_dir};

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
    let output = attempt(directory.path(), 30, "mkdir tried 2>/dev/null && exit 7; exit 0")?;
    let log = text(&output);
    assert!(output.status.success(), "{log}");
    assert!(log.contains("the tool: failed with status 7 after"), "{log}");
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
    assert_eq!(fs::read_to_string(directory.path().join("tried"))?, "x\nx\n");
    Ok(())
}

/// A download often runs in a child, which the limit must stop as well: else it
/// goes on writing while the next attempt runs.
#[test]
fn a_command_past_the_limit_is_stopped_with_its_children() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let start = Instant::now();
    let output = attempt(directory.path(), 1, "(sleep 6; echo late > late) & wait")?;
    assert!(!output.status.success());
    assert!(start.elapsed() < Duration::from_secs(6), "the limit is late");
    assert!(text(&output).contains("the tool: stopped after"));
    std::thread::sleep(Duration::from_secs(7).saturating_sub(start.elapsed()));
    assert!(!directory.path().join("late").exists());
    Ok(())
}

/// By default all attempts and the pauses between them end within ten minutes.
#[test]
fn the_default_limits_end_within_ten_minutes() -> Result<()> {
    let script = fs::read_to_string(tools_dir()?.join("attempt.sh"))?;
    let default = |name: &str| -> u32 {
        let (_, rest) = script.split_once(&format!("${{{name}:-")).expect(name);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().expect("a number")
    };
    let attempts = default("ATTEMPTS");
    let pauses: u32 = (1..attempts).map(|n| n * default("ATTEMPT_PAUSE")).sum();
    // A command that ignores the first signal gets five seconds more.
    assert!(attempts * (default("ATTEMPT_LIMIT") + 5) + pauses < 600);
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
