// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Offline installer regression tests using real archives and stub downloads.

#![cfg(unix)]

mod channels;
mod environment;
mod smoke;
mod workflows;

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};
use tempfile::TempDir;

use crate::support::{repo_root, sha256_hex, write_tar_gz};
use vlie_test_support::write_executable;

enum Flavor {
    Shell,
    PowerShell { wrapper: PathBuf },
}

struct InstallerFixture {
    _temp: TempDir,
    root: PathBuf,
    bin: PathBuf,
    assets: PathBuf,
    destination: PathBuf,
    /// The release list that the GitHub API stand-in answers with.
    feed: PathBuf,
    /// Every request and `gh` command, one per line.
    log: PathBuf,
    archive: PathBuf,
    archive_platform: String,
    env: BTreeMap<String, OsString>,
    flavor: Flavor,
}

impl InstallerFixture {
    fn new_shell() -> Result<Self> {
        let fixture = Self::new_base("linux-x64-glibc", Flavor::Shell)?;
        fixture.stub(
            "uname",
            r#"case "$1" in -m) echo x86_64;; -s) echo Linux;; esac"#,
        )?;
        fixture.stub("getconf", r#"echo "glibc 2.35""#)?;
        fixture.stub(
            "cp",
            r#"
if [ "${FAIL_SECOND:-}" = copy ]; then
    case "$1:$2" in */vlied:*/.vlie-install.*/vlied) echo "cannot copy vlied" >&2; exit 1;; esac
fi
exec /bin/cp "$@"
"#,
        )?;
        fixture.stub(
            "mv",
            r#"
if [ "${FAIL_SECOND:-}" = rename ]; then
    case "$2" in */.vlie-install.*/vlied) echo "cannot rename vlied" >&2; exit 1;; esac
fi
exec /bin/mv "$@"
"#,
        )?;
        Ok(fixture)
    }

    fn new_powershell() -> Result<Option<Self>> {
        if which::which("pwsh").is_err() {
            if env::var_os("CI").is_some() {
                bail!("PowerShell 7 (pwsh) is required in CI");
            }
            return Ok(None);
        }
        let arch = match env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            other => bail!("unsupported arch {other}"),
        };
        let platform = if cfg!(target_os = "macos") {
            format!("darwin-{arch}")
        } else {
            format!("linux-{arch}-glibc")
        };
        let mut fixture = Self::new_base(
            &platform,
            Flavor::PowerShell {
                wrapper: PathBuf::new(),
            },
        )?;
        let wrapper = fixture.root.join("run-installer.ps1");
        write_executable(
            &wrapper,
            r#"
function Invoke-RestMethod {
    param($Uri, $Headers, $MaximumRedirection)
    Add-Content -LiteralPath $env:LOG -Value $Uri
    if ($Headers) {
        $follows = if ($MaximumRedirection -eq 0) { 'no redirect' } else { 'redirects' }
        Add-Content -LiteralPath $env:LOG -Value "sent $($Headers.Authorization) to $Uri, following $follows"
        if ($env:TOKEN_STATUS -and $env:TOKEN_STATUS -ne '200') { throw "status $env:TOKEN_STATUS" }
    }
    Get-Content -LiteralPath $env:FEED -Raw | ConvertFrom-Json
}
function Invoke-WebRequest {
    param($Uri, $OutFile)
    Add-Content -LiteralPath $env:LOG -Value $Uri
    Microsoft.PowerShell.Management\Copy-Item -LiteralPath (Join-Path $env:ASSETS ($Uri -split '/')[-1]) -Destination $OutFile
}
function Copy-Item {
    param($LiteralPath, $Destination)
    if ($env:FAIL_SECOND -eq 'copy' -and $Destination -like '*/.vlie-install.*/vlied') {
        throw 'cannot copy vlied'
    }
    Microsoft.PowerShell.Management\Copy-Item -LiteralPath $LiteralPath -Destination $Destination
}
function Move-Item {
    param($LiteralPath, $Destination, [switch]$Force)
    if ($env:FAIL_SECOND -eq 'rename' -and $LiteralPath -like '*/.vlie-install.*/vlied') {
        throw 'cannot rename vlied'
    }
    Microsoft.PowerShell.Management\Move-Item -LiteralPath $LiteralPath -Destination $Destination -Force:$Force
}
& $env:INSTALLER_PATH @args
"#,
        )?;
        fixture.env.insert(
            "INSTALLER_PATH".to_owned(),
            repo_root()?.join("install.ps1").into_os_string(),
        );
        fixture.flavor = Flavor::PowerShell { wrapper };
        Ok(Some(fixture))
    }

    fn new_base(archive_platform: &str, flavor: Flavor) -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().to_path_buf();
        let bin = root.join("bin");
        let assets = root.join("assets");
        fs::create_dir(&bin)?;
        fs::create_dir(&assets)?;
        let destination = root.join("installed pair");

        let mut env_map = BTreeMap::new();
        for (k, v) in env::vars_os() {
            if let Ok(key) = k.into_string() {
                env_map.insert(key, v);
            }
        }
        let mut path_entries = vec![bin.clone()];
        if let Some(existing) = env_map.get("PATH") {
            path_entries.extend(env::split_paths(existing));
        }
        env_map.insert("PATH".to_owned(), env::join_paths(path_entries)?);
        env_map.insert("GH_TOKEN".to_owned(), OsString::from("fixture"));
        env_map.insert("ASSETS".to_owned(), assets.as_os_str().to_owned());
        env_map.remove("GITHUB_TOKEN");
        let feed = root.join("releases.json");
        fs::write(&feed, r#"[{"tag_name":"v1.2.3","draft":false}]"#)?;
        env_map.insert("FEED".to_owned(), feed.as_os_str().to_owned());
        let log = root.join("requests.log");
        fs::write(&log, "")?;
        env_map.insert("LOG".to_owned(), log.as_os_str().to_owned());
        // PowerShell then reports an error without color codes.
        env_map.insert("NO_COLOR".to_owned(), OsString::from("1"));

        let mut fixture = Self {
            _temp: temp,
            root,
            bin,
            assets,
            destination,
            feed,
            log,
            archive: PathBuf::new(),
            archive_platform: archive_platform.to_owned(),
            env: env_map,
            flavor,
        };
        fixture.publish("1.2.3")?;
        // The status that GitHub answers a call with a token with is
        // `TOKEN_STATUS`. A redirect has a body, and `-f` accepts it.
        fixture.stub(
            "curl",
            r#"
url="" out="" sent="" format="" follows="no redirect" curlrc="the user's configuration"
if [ "$1" = -q ]; then curlrc="no configuration"; shift; fi
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) out=$2; shift 2 ;;
        -w) format=$2; shift 2 ;;
        --config)
            while IFS= read -r line; do sent="$sent${line#header = }"; done
            shift 2 ;;
        --no-location) follows="no redirect"; shift ;;
        --location* | -[!-]*L*) follows=redirects; shift ;;
        -*) shift ;;
        *) url=$1; shift ;;
    esac
done
echo "$url" >> "$LOG"
if [ -n "$sent" ]; then
    sent=${sent#\"Authorization: }
    echo "sent ${sent%\"} to $url, following $follows and $curlrc" >> "$LOG"
    case "${TOKEN_STATUS:-200}" in
        200) ;;
        3*) echo '{"message":"Moved Permanently"}' > "$out"; printf %s "$TOKEN_STATUS"; exit 0 ;;
        *) printf %s "$TOKEN_STATUS"; exit 22 ;;
    esac
fi
case "$url" in
    *api.github.com*) cp "$FEED" "$out" ;;
    *) cp "$ASSETS/${url##*/}" "$out" ;;
esac
if [ -n "$format" ]; then printf 200; fi
"#,
        )?;
        fixture.stub(
            "gh",
            r#"
echo "$*" >> "$LOG"
case "$1" in
    --version) echo "gh version ${GH_VERSION:-2.108.0}" ;;
    auth) test "${GH_UNAUTHENTICATED:-}" != yes ;;
    release) test "${GH_REFUSED:-}" != yes && cp "$ASSETS/$7" "$9/$7" ;;
    attestation) test "${FAIL_ATTESTATION:-}" != yes ;;
    *) exit 1 ;;
esac
"#,
        )?;
        Ok(fixture)
    }

    /// Make the archive of `version` the only asset, with its checksum.
    fn publish(&mut self, version: &str) -> Result<()> {
        if self.archive.is_file() {
            fs::remove_file(&self.archive)?;
        }
        let name = format!("vlie-{version}-{}.tar.gz", self.archive_platform);
        self.archive = self.assets.join(&name);
        let client = format!(
            "#!/bin/sh\nif [ \"${{2:-}}\" = \"--json\" ]; then \
             echo '{{\"build_id\":\"fixture-build\"}}'; else echo 'vlie {version}'; fi\n"
        );
        let engine = format!(
            "#!/bin/sh\nif [ \"${{1:-}}\" = \"--build-id\" ]; then \
             echo 'fixture-build'; else echo 'vlie {version}'; fi\n"
        );
        write_tar_gz(
            &self.archive,
            &[
                ("vlie", client.as_bytes(), 0o755),
                ("vlied", engine.as_bytes(), 0o755),
            ],
        )?;
        let digest = sha256_hex(&self.archive)?;
        fs::write(
            self.assets.join("SHA256SUMS"),
            format!("{digest}  {name}\n"),
        )?;
        Ok(())
    }

    fn stub(&self, name: &str, body: &str) -> Result<()> {
        let script = self.bin.join(name);
        write_executable(&script, format!("#!/bin/sh\nset -eu\n{body}\n"))?;
        Ok(())
    }

    fn install(&self, args: &[&str]) -> Result<Output> {
        let mut cmd = self.installer()?;
        Ok(cmd
            .arg("--dir")
            .arg(&self.destination)
            .args(args)
            .output()?)
    }

    /// The installer in the fixture's environment, with no argument yet.
    fn installer(&self) -> Result<Command> {
        let mut cmd = match &self.flavor {
            Flavor::Shell => {
                let mut c = Command::new("sh");
                c.arg(repo_root()?.join("install.sh"));
                c
            }
            Flavor::PowerShell { wrapper } => {
                let mut c = Command::new("pwsh");
                c.args(["-NoProfile", "-File"]).arg(wrapper);
                c
            }
        };
        cmd.env_clear().envs(&self.env);
        Ok(cmd)
    }
}

fn run_all_cases(mut make: impl FnMut() -> Result<Option<InstallerFixture>>) -> Result<()> {
    // 1. verified_pair_and_explicit_reinstall
    {
        let Some(f) = make()? else {
            return Ok(());
        };
        let res = f.install(&["--version", "1.2.3"])?;
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        let out = Command::new(f.destination.join("vlie"))
            .arg("version")
            .output()?;
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "vlie 1.2.3");
        assert!(f.destination.join("vlied").is_file());
        assert!(f.install(&["--version", "1.2.3"])?.status.success());
    }

    // 2. corruption_and_attestation_failure_leave_destination_absent
    {
        let mut f = make()?.context("fixture")?;
        f.env
            .insert("FAIL_ATTESTATION".to_owned(), OsString::from("yes"));
        let res = f.install(&["--version", "1.2.3"])?;
        assert!(!res.status.success());
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .to_lowercase()
                .contains("attestation verification failed")
        );
        assert!(!f.destination.exists());
        f.env.remove("FAIL_ATTESTATION");

        let mut file = OpenOptions::new().append(true).open(&f.archive)?;
        file.write_all(b"corruption")?;
        let res = f.install(&["--version", "1.2.3"])?;
        assert!(String::from_utf8_lossy(&res.stderr).contains("does not match SHA256SUMS"));
        assert!(!res.status.success());
        assert!(!f.destination.exists());
    }

    // 3. unavailable_attestation_uses_verified_checksum
    {
        let mut f = make()?.context("fixture")?;
        f.env
            .insert("FAIL_ATTESTATION".to_owned(), OsString::from("yes"));
        for (key, val, message) in [
            ("GH_VERSION", "2.67.0", "2.68 or later"),
            ("GH_UNAUTHENTICATED", "yes", "not authenticated"),
        ] {
            f.env.insert(key.to_owned(), OsString::from(val));
            f.env.remove("GH_TOKEN");
            let res = f.install(&["--version", "1.2.3"])?;
            assert!(
                res.status.success(),
                "{}",
                String::from_utf8_lossy(&res.stderr)
            );
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&res.stdout),
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(combined.contains(message), "{combined}");
            assert!(
                combined.to_lowercase().contains("verified checksum only"),
                "{combined}"
            );
            f.env.remove(key);
        }
    }

    // 4. missing_github_cli_uses_verified_checksum
    {
        let mut f = make()?.context("fixture")?;
        fs::remove_file(f.bin.join("gh"))?;
        f.env.remove("GH_TOKEN");
        for command in [
            "sh",
            "pwsh",
            "grep",
            "sed",
            "awk",
            "tr",
            "mktemp",
            "tar",
            "gzip",
            "sha256sum",
            "shasum",
            "mkdir",
            "chmod",
            "rm",
            "getconf",
        ] {
            if let Ok(executable) = which::which(command)
                && !f.bin.join(command).exists()
            {
                symlink(executable, f.bin.join(command))?;
            }
        }
        f.env
            .insert("PATH".to_owned(), f.bin.as_os_str().to_owned());
        let res = f.install(&["--version", "1.2.3"])?;
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );
        assert!(
            combined.to_lowercase().contains("verified checksum only"),
            "{combined}"
        );
    }

    // 5. downgrade_requires_explicit_version
    {
        let f = make()?.context("fixture")?;
        let res = f.install(&[])?;
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        let client = f.destination.join("vlie");
        let out = Command::new(&client).arg("version").output()?;
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "vlie 1.2.3");
        write_executable(&client, "#!/bin/sh\necho 'vlie 2.0.0'\n")?;
        let res = f.install(&[])?;
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .to_lowercase()
                .contains("refusing downgrade")
        );
        assert!(!res.status.success());
        assert!(f.install(&["--version", "1.2.3"])?.status.success());
    }

    // 6. linux_musl_archive_selection
    {
        let f = make()?.context("fixture")?;
        if f.archive_platform.ends_with("-glibc") {
            f.stub("getconf", "exit 1")?;
            f.stub("ldd", "echo 'musl libc'; exit 1")?;
            let musl_name = f
                .archive
                .file_name()
                .and_then(|n| n.to_str())
                .context("archive file name")?
                .replace("-glibc", "-musl");
            let musl_archive = f.assets.join(&musl_name);
            fs::rename(&f.archive, &musl_archive)?;
            let digest = sha256_hex(&musl_archive)?;
            fs::write(
                f.assets.join("SHA256SUMS"),
                format!("{digest}  {musl_name}\n"),
            )?;
            let res = f.install(&["--version", "1.2.3"])?;
            assert!(
                res.status.success(),
                "{}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(f.destination.join("vlied").is_file());
        }
    }

    // 7. default_upgrade_replaces_both_old_binaries
    {
        let f = make()?.context("fixture")?;
        fs::create_dir_all(&f.destination)?;
        for name in ["vlie", "vlied"] {
            let binary = f.destination.join(name);
            write_executable(&binary, "#!/bin/sh\necho 'vlie 1.0.0'\n")?;
        }
        let res = f.install(&[])?;
        assert!(
            res.status.success(),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        for name in ["vlie", "vlied"] {
            let out = Command::new(f.destination.join(name))
                .arg("version")
                .output()?;
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "vlie 1.2.3");
        }
    }

    // 8. failed_engine_rename_removes_new_client
    {
        let mut f = make()?.context("fixture")?;
        f.env
            .insert("FAIL_SECOND".to_owned(), OsString::from("rename"));
        let res = f.install(&["--version", "1.2.3"])?;
        assert!(!res.status.success());
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .to_lowercase()
                .contains("vlied")
        );
        assert_eq!(fs::read_dir(&f.destination)?.count(), 0);
    }

    // 9. failed_second_copy_or_rename_preserves_old_pair
    {
        let mut f = make()?.context("fixture")?;
        fs::create_dir_all(&f.destination)?;
        let client = f.destination.join("vlie");
        let engine = f.destination.join("vlied");
        for binary in [&client, &engine] {
            write_executable(binary, "#!/bin/sh\necho 'vlie 1.0.0'\n")?;
        }
        let before = (fs::read(&client)?, fs::read(&engine)?);
        for failure in ["copy", "rename"] {
            f.env
                .insert("FAIL_SECOND".to_owned(), OsString::from(failure));
            let res = f.install(&["--version", "1.2.3"])?;
            assert!(!res.status.success());
            assert!(
                String::from_utf8_lossy(&res.stderr)
                    .to_lowercase()
                    .contains("vlied")
            );
            assert_eq!((fs::read(&client)?, fs::read(&engine)?), before);
            let mut names: Vec<String> = fs::read_dir(&f.destination)?
                .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
                .collect::<Result<_>>()?;
            names.sort();
            assert_eq!(names, ["vlie", "vlied"]);
        }
    }
    Ok(())
}

#[test]
fn installers_shell_cases() -> Result<()> {
    run_all_cases(|| Ok(Some(InstallerFixture::new_shell()?)))
}

#[test]
fn installers_powershell_cases() -> Result<()> {
    run_all_cases(InstallerFixture::new_powershell)
}

#[test]
fn installers_local_candidate_install_checks_checksum_and_installs_pair() -> Result<()> {
    let mut f = InstallerFixture::new_shell()?;
    let home = f.root.join("home");
    fs::create_dir(&home)?;
    let destination = home.join(".local/bin");
    f.stub("gh", "exit 1")?;
    f.stub("curl", "exit 1")?;
    f.env.insert("HOME".to_owned(), home.into_os_string());

    let run = |extra: &[&str]| -> Result<Output> {
        Ok(Command::new("sh")
            .arg(repo_root()?.join("install.sh"))
            .arg("--assets")
            .arg(&f.assets)
            .args(extra)
            .env_clear()
            .envs(&f.env)
            .output()?)
    };

    let res = run(&[])?;
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("--assets requires --version"));
    assert!(!destination.exists());

    let sums = f.assets.join("SHA256SUMS");
    let original = fs::read_to_string(&sums)?;
    let archive_name = f
        .archive
        .file_name()
        .and_then(|n| n.to_str())
        .context("archive file name")?;
    fs::write(&sums, format!("{}  {archive_name}\n", "0".repeat(64)))?;
    let res = run(&["--version", "1.2.3"])?;
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("does not match SHA256SUMS"));
    assert!(!destination.exists());

    fs::write(&sums, original)?;
    let res = run(&["--version", "1.2.3"])?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    for name in ["vlie", "vlied"] {
        let out = Command::new(destination.join(name)).output()?;
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "vlie 1.2.3");
    }
    Ok(())
}

#[test]
fn installers_powershell_local_candidate_install_checks_checksum_and_installs_pair() -> Result<()> {
    let Some(mut f) = InstallerFixture::new_powershell()? else {
        return Ok(());
    };
    let home = f.root.join("home");
    fs::create_dir(&home)?;
    let destination = home.join(".local/bin");
    f.stub("gh", "exit 1")?;
    f.stub("curl", "exit 1")?;
    f.env.insert("HOME".to_owned(), home.into_os_string());

    let run = |extra: &[&str]| -> Result<Output> {
        Ok(Command::new("pwsh")
            .args(["-NoProfile", "-File"])
            .arg(repo_root()?.join("install.ps1"))
            .arg("--assets")
            .arg(&f.assets)
            .args(extra)
            .env_clear()
            .envs(&f.env)
            .output()?)
    };

    let res = run(&[])?;
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("--assets requires --version"));
    assert!(!destination.exists());

    let sums = f.assets.join("SHA256SUMS");
    let original = fs::read_to_string(&sums)?;
    let archive_name = f
        .archive
        .file_name()
        .and_then(|n| n.to_str())
        .context("archive file name")?;
    fs::write(&sums, format!("{}  {archive_name}\n", "0".repeat(64)))?;
    let res = run(&["--version", "1.2.3"])?;
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("does not match SHA256SUMS"));
    assert!(!destination.exists());

    fs::write(&sums, original)?;
    let res = run(&["--version", "1.2.3"])?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    for name in ["vlie", "vlied"] {
        let out = Command::new(destination.join(name)).output()?;
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "vlie 1.2.3");
    }
    Ok(())
}
