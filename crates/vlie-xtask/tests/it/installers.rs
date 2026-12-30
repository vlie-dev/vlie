// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Offline installer regression tests using real archives and stub downloads.

#![cfg(unix)]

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
    [pscustomobject]@{ tag_name = 'v1.2.3' }
}
function Invoke-WebRequest {
    param($Uri, $OutFile)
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

        let archive = assets.join(format!("vlie-1.2.3-{archive_platform}.tar.gz"));
        let client_body = b"#!/bin/sh\nif [ \"${2:-}\" = \"--json\" ]; then echo '{\"build_id\":\"fixture-build\"}'; else echo 'vlie 1.2.3'; fi\n";
        let engine_body = b"#!/bin/sh\nif [ \"${1:-}\" = \"--build-id\" ]; then echo 'fixture-build'; else echo 'vlie 1.2.3'; fi\n";
        write_tar_gz(
            &archive,
            &[("vlie", client_body, 0o755), ("vlied", engine_body, 0o755)],
        )?;
        let digest = sha256_hex(&archive)?;
        let archive_name = archive
            .file_name()
            .and_then(|n| n.to_str())
            .context("archive file name")?;
        fs::write(
            assets.join("SHA256SUMS"),
            format!("{digest}  {archive_name}\n"),
        )?;

        let fixture = Self {
            _temp: temp,
            root,
            bin,
            assets,
            destination,
            archive,
            archive_platform: archive_platform.to_owned(),
            env: env_map,
            flavor,
        };
        fixture.stub(
            "curl",
            r#"
case "$2" in
    *api.github.com*) printf '{\n "tag_name": "v1.2.3"\n}\n' ;;
    *) cp "$ASSETS/${2##*/}" "$4" ;;
esac
"#,
        )?;
        fixture.stub(
            "gh",
            r#"
case "$1" in
    --version) echo "gh version ${GH_VERSION:-2.108.0}" ;;
    auth) test "${GH_UNAUTHENTICATED:-}" != yes ;;
    release) cp "$ASSETS/$7" "$9/$7" ;;
    attestation) test "${FAIL_ATTESTATION:-}" != yes ;;
    *) exit 1 ;;
esac
"#,
        )?;
        Ok(fixture)
    }

    fn stub(&self, name: &str, body: &str) -> Result<()> {
        let script = self.bin.join(name);
        write_executable(&script, format!("#!/bin/sh\nset -eu\n{body}\n"))?;
        Ok(())
    }

    fn install(&self, args: &[&str]) -> Result<Output> {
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
        Ok(cmd
            .arg("--dir")
            .arg(&self.destination)
            .args(args)
            .env_clear()
            .envs(&self.env)
            .output()?)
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

#[test]
fn installers_xtask_installer_smoke_local_checks_install_reinstall_and_corruption() -> Result<()> {
    let f = InstallerFixture::new_shell()?;
    vlie_test_support::copy_executable(
        repo_root()?.join("install.sh"),
        f.assets.join("install.sh"),
    )?;
    // Preparation runs offline with --assets and must not need gh or curl.
    f.stub("gh", "exit 1")?;
    f.stub("curl", "exit 1")?;
    let res = Command::new(crate::xtask())
        .args(["installer-smoke", "--assets"])
        .arg(&f.assets)
        .arg("1.2.3")
        .env_clear()
        .envs(&f.env)
        .output()?;
    assert!(
        res.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_draft_verifies_download_attestation_and_version() -> Result<()>
{
    let f = InstallerFixture::new_shell()?;
    vlie_test_support::copy_executable(
        repo_root()?.join("install.sh"),
        f.assets.join("install.sh"),
    )?;
    let gh_log = f.root.join("gh.log");
    f.stub(
        "gh",
        &format!(
            r#"
echo "$*" >> "{}"
case "$1" in
    --version) echo "gh version 2.108.0" ;;
    auth) exit 0 ;;
    release)
        pattern=""; dir=""
        while [ "$#" -gt 0 ]; do
            case "$1" in
                --pattern) pattern="$2"; shift 2 ;;
                --dir) dir="$2"; shift 2 ;;
                *) shift ;;
            esac
        done
        cp "$ASSETS/$pattern" "$dir/$pattern" ;;
    attestation) exit 0 ;;
    *) exit 1 ;;
esac
"#,
            gh_log.display()
        ),
    )?;
    let res = Command::new(crate::xtask())
        .args(["installer-smoke", "1.2.3"])
        .env_clear()
        .envs(&f.env)
        .output()?;
    assert!(
        res.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    let log = fs::read_to_string(&gh_log)?;
    assert!(log.contains("release download v1.2.3"), "{log}");
    assert!(log.contains("attestation verify"), "{log}");
    Ok(())
}

fn run_local_installer_smoke_with_stub_installer(installer_body: &str) -> Result<Output> {
    let f = InstallerFixture::new_shell()?;
    write_executable(f.assets.join("install.sh"), installer_body)?;
    Ok(Command::new(crate::xtask())
        .args(["installer-smoke", "--assets"])
        .arg(&f.assets)
        .arg("1.2.3")
        .env_clear()
        .envs(&f.env)
        .output()?)
}

#[test]
fn installers_xtask_installer_smoke_refuses_accepted_corrupted_archive() -> Result<()> {
    let res = run_local_installer_smoke_with_stub_installer(
        r#"#!/bin/sh
set -eu
dir=""
while [ "$#" -gt 0 ]; do
    case "$1" in --dir) dir="$2"; shift 2 ;; *) shift ;; esac
done
mkdir -p "$dir"
printf '#!/bin/sh\nif [ "${2:-}" = "--json" ]; then echo '\''{"build_id":"fixture-build"}'\''; else echo "vlie 1.2.3"; fi\n' > "$dir/vlie"
printf '#!/bin/sh\necho "fixture-build"\n' > "$dir/vlied"
chmod +x "$dir/vlie" "$dir/vlied"
"#,
    )?;
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("Corrupted archive was accepted"),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_refuses_mismatched_build_ids() -> Result<()> {
    let res = run_local_installer_smoke_with_stub_installer(
        r#"#!/bin/sh
set -eu
dir=""
while [ "$#" -gt 0 ]; do
    case "$1" in --dir) dir="$2"; shift 2 ;; *) shift ;; esac
done
mkdir -p "$dir"
printf '#!/bin/sh\nif [ "${2:-}" = "--json" ]; then echo '\''{"build_id":"AAA"}'\''; else echo "vlie 1.2.3"; fi\n' > "$dir/vlie"
printf '#!/bin/sh\necho "BBB"\n' > "$dir/vlied"
chmod +x "$dir/vlie" "$dir/vlied"
"#,
    )?;
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("installed build IDs differ")
            && stderr.contains("AAA")
            && stderr.contains("BBB"),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_refuses_wrong_installed_version() -> Result<()> {
    let res = run_local_installer_smoke_with_stub_installer(
        r#"#!/bin/sh
set -eu
dir=""
while [ "$#" -gt 0 ]; do
    case "$1" in --dir) dir="$2"; shift 2 ;; *) shift ;; esac
done
mkdir -p "$dir"
for name in vlie vlied; do
    printf '#!/bin/sh\necho "vlie 9.9.9"\n' > "$dir/$name"
    chmod +x "$dir/$name"
done
"#,
    )?;
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(stderr.contains("vlie 9.9.9"), "{stderr}");
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_refuses_pair_mutation_on_failed_install() -> Result<()> {
    let res = run_local_installer_smoke_with_stub_installer(
        r#"#!/bin/sh
set -eu
dir=""
while [ "$#" -gt 0 ]; do
    case "$1" in --dir) dir="$2"; shift 2 ;; *) shift ;; esac
done
mkdir -p "$dir"
if [ -f "$dir/vlie" ] && [ -f "$dir/reinstalled" ]; then
    printf 'tampered' > "$dir/vlie"
    echo "does not match SHA256SUMS" >&2
    exit 1
fi
if [ -f "$dir/vlie" ]; then
    : > "$dir/reinstalled"
fi
printf '#!/bin/sh\nif [ "${2:-}" = "--json" ]; then echo '\''{"build_id":"fixture-build"}'\''; else echo "vlie 1.2.3"; fi\n' > "$dir/vlie"
printf '#!/bin/sh\necho "fixture-build"\n' > "$dir/vlied"
chmod +x "$dir/vlie" "$dir/vlied"
"#,
    )?;
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("Failed install changed the pair"),
        "{stderr}"
    );
    Ok(())
}
