// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release sign-macos`, and the checks of a signed pair.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use clap::Args;
use regex::Regex;
use serde_json::Value;

use super::archive::SIGNING;
use super::platforms::Platform;
use super::{canonical_path, capture, run_command};

/// The recorded status of a pair that Apple accepted.
pub(super) const SIGNED: &str = "signed and notarized";

const SECRETS: [&str; 5] = [
    "APPLE_CERTIFICATE_P12",
    "APPLE_CERTIFICATE_PASSWORD",
    "APPLE_TEAM_ID",
    "APPLE_ID",
    "APPLE_APP_PASSWORD",
];

#[derive(Args)]
pub(crate) struct SignMacosArgs {
    /// The platform of the pair.
    platform: String,
    /// The folder with both executables, which gets the file `signing`.
    binaries: PathBuf,
}

pub struct Secrets {
    certificate: String,
    certificate_password: String,
    team: String,
    account: String,
    app_password: String,
}

/// Signs the pair in place, and has Apple notarize it. The secrets come from
/// the environment. Without any of them, the pair stays unsigned.
pub(super) fn sign(args: &SignMacosArgs) -> Result<()> {
    let platform = Platform::find(&args.platform)?;
    ensure!(platform.is_macos(), "{} is not a Mac", platform.name);
    let binaries = platform.binaries().map(|name| args.binaries.join(name));
    for binary in &binaries {
        ensure!(binary.is_file(), "{} is missing", binary.display());
        make_executable(binary)?;
    }
    let secrets = secrets(SECRETS.map(|name| std::env::var(name).unwrap_or_default()))
        .with_context(|| platform.name)?;
    let status = if let Some(secrets) = secrets {
        sign_with(&secrets, platform, &binaries)?;
        SIGNED
    } else {
        let _ = writeln!(
            std::io::stdout(),
            "::warning title=Unsigned binary::{} is not signed or notarized: the repository has no Apple signing secrets",
            platform.name
        );
        "unsigned"
    };
    fs::write(args.binaries.join(SIGNING), format!("{status}\n"))?;
    Ok(())
}

/// All of the secrets, or none. Some of them alone are a mistake.
pub fn secrets(values: [String; 5]) -> Result<Option<Secrets>> {
    let present = values.iter().filter(|value| !value.is_empty()).count();
    if present == 0 {
        return Ok(None);
    }
    ensure!(
        present == values.len(),
        "only {present} of the 5 Apple signing secrets are set"
    );
    let [
        certificate,
        certificate_password,
        team,
        account,
        app_password,
    ] = values;
    Ok(Some(Secrets {
        certificate,
        certificate_password,
        team,
        account,
        app_password,
    }))
}

fn sign_with(secrets: &Secrets, platform: &Platform, binaries: &[PathBuf]) -> Result<()> {
    let work = tempfile::tempdir()?;
    {
        // The keychain is gone before the pair leaves this machine.
        let keychain = Keychain::create(&canonical_path(work.path())?, secrets)?;
        let identity = keychain.identity(&secrets.team)?;
        for binary in binaries {
            let mut command = Command::new("codesign");
            command.args([
                "--force",
                "--options",
                "runtime",
                "--timestamp",
                "--keychain",
            ]);
            command.arg(&keychain.path).args(["--sign", &identity]);
            run_command("codesign --sign", command.arg(binary))?;
            let mut command = Command::new("codesign");
            command.args(["--verify", "--strict", "--verbose=2"]);
            run_command("codesign --verify", command.arg(binary))?;
        }
    }
    notarize(secrets, platform, binaries, work.path())
}

/// A keychain with the certificate alone. Dropping it deletes it, and gives
/// back the list of keychains that `codesign` searches.
struct Keychain {
    path: PathBuf,
    searched: Vec<String>,
}

impl Keychain {
    fn create(directory: &Path, secrets: &Secrets) -> Result<Self> {
        let password = capture(Command::new("openssl").args(["rand", "-hex", "32"]))?;
        let searched = search_list(&capture(security("list-keychains").args(["-d", "user"]))?);
        let path = directory.join("vlie-signing.keychain-db");
        run_command(
            "security create-keychain",
            security("create-keychain")
                .args(["-p", &password])
                .arg(&path),
        )?;
        // From here on, a failure deletes the keychain.
        let keychain = Self { path, searched };
        let path = &keychain.path;
        run_command(
            "security set-keychain-settings",
            security("set-keychain-settings")
                .args(["-lut", "3600"])
                .arg(path),
        )?;
        run_command(
            "security unlock-keychain",
            security("unlock-keychain")
                .args(["-p", &password])
                .arg(path),
        )?;
        let encoded: String = secrets.certificate.split_whitespace().collect();
        let decoded = BASE64_STANDARD
            .decode(encoded)
            .map_err(|_| anyhow::anyhow!("APPLE_CERTIFICATE_P12 is not Base64"))?;
        let certificate = tempfile::NamedTempFile::new_in(directory)?;
        fs::write(certificate.path(), decoded)?;
        run_command(
            "security import",
            security("import")
                .arg(certificate.path())
                .args(["-f", "pkcs12", "-k"])
                .arg(path)
                .args(["-P", &secrets.certificate_password])
                .args(["-T", "/usr/bin/codesign"]),
        )?;
        certificate.close()?;
        run_command(
            "security set-key-partition-list",
            security("set-key-partition-list")
                .args(["-S", "apple-tool:,apple:,codesign:", "-s", "-k", &password])
                .arg(path)
                .stdout(Stdio::null()),
        )?;
        run_command(
            "security list-keychains",
            security("list-keychains")
                .args(["-d", "user", "-s"])
                .arg(path),
        )?;
        Ok(keychain)
    }

    pub fn identity(&self, team: &str) -> Result<String> {
        let found = capture(
            security("find-identity")
                .args(["-v", "-p", "codesigning"])
                .arg(&self.path),
        )?;
        identity(&found, team).map(str::to_owned).with_context(|| {
            format!("no Developer ID Application identity for team {team} in the certificate")
        })
    }
}

impl Drop for Keychain {
    fn drop(&mut self) {
        let mut restore = security("list-keychains");
        restore.args(["-d", "user", "-s"]).args(&self.searched);
        let restored = run_command("security list-keychains", &mut restore);
        let mut delete = security("delete-keychain");
        let deleted = run_command("security delete-keychain", delete.arg(&self.path));
        for error in [restored.err(), deleted.err()].into_iter().flatten() {
            let _ = writeln!(std::io::stderr(), "::warning::{error:#}");
        }
    }
}

fn security(command: &str) -> Command {
    let mut security = Command::new("security");
    security.arg(command);
    security
}

/// The quoted paths that `security list-keychains` prints, one on a line.
pub fn search_list(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.trim().trim_matches('"').to_owned())
        .filter(|path| !path.is_empty())
        .collect()
}

/// The hash of the team's identity in a line such as
/// `1) <hash> "Developer ID Application: <name> (<team>)"`.
pub fn identity<'a>(found: &'a str, team: &str) -> Option<&'a str> {
    let team = format!("({team})");
    found
        .lines()
        .find(|line| line.contains("Developer ID Application") && line.contains(&team))?
        .split_whitespace()
        .nth(1)
}

/// `notarytool` takes a zip, and a bare executable can't hold a stapled ticket,
/// so Gatekeeper asks Apple when the executable first runs.
fn notarize(
    secrets: &Secrets,
    platform: &Platform,
    binaries: &[PathBuf],
    work: &Path,
) -> Result<()> {
    let stage = work.join("notarize");
    fs::create_dir(&stage)?;
    for binary in binaries {
        fs::copy(
            binary,
            stage.join(binary.file_name().context("a file name")?),
        )?;
    }
    let submission = work.join("vlie-notarize.zip");
    let mut ditto = Command::new("ditto");
    ditto.args(["-c", "-k"]).arg(&stage).arg(&submission);
    run_command("ditto", &mut ditto)?;

    let mut submit = notarytool(secrets, "submit", submission.as_os_str());
    submit.args(["--wait", "--timeout", "30m", "--output-format", "json"]);
    // A rejected or late submission fails the command, and its JSON still names
    // the submission, whose log says why.
    let output = submit
        .stderr(Stdio::inherit())
        .output()
        .context("running notarytool")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (status, id) = submission_result(&text);
    if output.status.success() && status.as_deref() == Some("Accepted") {
        let _ = writeln!(
            std::io::stdout(),
            "Notarized {} as submission {}",
            platform.name,
            id.unwrap_or_default()
        );
        return Ok(());
    }
    let _ = writeln!(std::io::stdout(), "{text}");
    if let Some(id) = &id {
        let mut log = notarytool(secrets, "log", id.as_ref());
        if let Err(error) = run_command("notarytool log", &mut log) {
            let _ = writeln!(std::io::stdout(), "{error:#}");
        }
    }
    bail!(
        "notarization of {} ended '{}', submission '{}'",
        platform.name,
        status.as_deref().unwrap_or("without a status"),
        id.as_deref().unwrap_or("none")
    )
}

fn notarytool(secrets: &Secrets, action: &str, subject: &std::ffi::OsStr) -> Command {
    let mut command = Command::new("xcrun");
    command.args(["notarytool", action]).arg(subject);
    command.args(["--apple-id", &secrets.account]);
    command.args(["--team-id", &secrets.team]);
    command.args(["--password", &secrets.app_password]);
    command
}

/// The status and the ID that `notarytool submit` reports.
pub fn submission_result(text: &str) -> (Option<String>, Option<String>) {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let field = |name: &str| value[name].as_str().map(str::to_owned);
    (field("status"), field("id"))
}

/// Checks the architecture and, for a signed pair, what a recipient's Mac
/// checks (REQ-9961). Returns the name of this system.
pub(super) fn verify(platform: &Platform, binaries: &[&Path], signed: bool) -> Result<String> {
    let arch = capture(Command::new("uname").arg("-m"))?;
    let runs = matches!(
        (platform.name, arch.as_str()),
        ("darwin-x64", "x86_64") | ("darwin-arm64", "arm64")
    );
    ensure!(runs, "this {arch} Mac can't run a {} binary", platform.name);
    for binary in binaries {
        let archs = capture(Command::new("lipo").arg("-archs").arg(binary))?;
        ensure!(
            archs == arch,
            "{} is built for {archs}, not for {arch}",
            binary.display()
        );
        if signed {
            verify_signature(binary).with_context(|| binary.display().to_string())?;
        }
    }
    let system = capture(Command::new("sw_vers").arg("-productVersion"))?;
    Ok(format!("{arch} (macOS {system})"))
}

fn verify_signature(binary: &Path) -> Result<()> {
    // What a browser leaves on a download.
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let mut quarantine = Command::new("xattr");
    quarantine.args([
        "-w",
        "com.apple.quarantine",
        &format!("0083;{now:x};Vlie verification;"),
    ]);
    run_command("the quarantine", quarantine.arg(binary))?;
    let mut verify = Command::new("codesign");
    verify.args(["--verify", "--strict", "--verbose=2"]);
    run_command("the check of the signature", verify.arg(binary))?;
    let display = Command::new("codesign")
        .args(["--display", "--verbose=4"])
        .arg(binary)
        .output()
        .context("running codesign")?;
    // The details go to standard error.
    let details = String::from_utf8_lossy(&display.stderr);
    ensure!(
        display.status.success(),
        "can't read the signature: {details}"
    );
    let _ = writeln!(std::io::stdout(), "{details}");
    check_details(&details)?;
    // A bare executable holds no stapled ticket, so this also asks Apple
    // whether the notarization was revoked.
    let mut notarized = Command::new("codesign");
    notarized.args([
        "--verify",
        "--strict",
        "--check-notarization",
        "--test-requirement==notarized",
    ]);
    run_command("the check of the notarization", notarized.arg(binary))
        .context("Apple has not notarized the binary")
}

pub fn check_details(details: &str) -> Result<()> {
    let runtime = Regex::new(r"(?m)^CodeDirectory .*flags=0x[0-9a-f]+\(.*runtime")?;
    ensure!(
        runtime.is_match(details),
        "the hardened runtime flag is not set"
    );
    ensure!(
        details
            .lines()
            .any(|line| line.starts_with("Authority=Developer ID Application:")),
        "the binary is not signed by a Developer ID Application identity"
    );
    ensure!(
        details.lines().any(|line| line.starts_with("Timestamp=")),
        "the signature has no secure timestamp"
    );
    Ok(())
}

/// An artifact download drops the mode.
#[cfg(unix)]
fn make_executable(binary: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(binary, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("changing the mode of {}", binary.display()))
}

#[cfg(not(unix))]
fn make_executable(_binary: &Path) -> Result<()> {
    bail!("macOS binaries are signed on macOS")
}

