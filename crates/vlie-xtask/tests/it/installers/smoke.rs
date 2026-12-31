// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `xtask installer-smoke` against local assets, a draft release and a container.

use std::fs;
use std::process::{Command, Output};

use anyhow::Result;
use vlie_test_support::write_executable;

use super::InstallerFixture;
use crate::support::repo_root;

/// A `gh` that serves the assets of a draft release, whatever the option order.
const DRAFT_GH: &str = r#"
echo "$*" >> "$LOG"
case "$1" in
    --version) echo "gh version 2.108.0" ;;
    auth) exit 0 ;;
    release)
        patterns=""; dir=""
        while [ "$#" -gt 0 ]; do
            case "$1" in
                --pattern) patterns="$patterns $2"; shift 2 ;;
                --dir) dir="$2"; shift 2 ;;
                *) shift ;;
            esac
        done
        for pattern in $patterns; do cp "$ASSETS/$pattern" "$dir/$pattern"; done ;;
    attestation) test "${FAIL_ATTESTATION:-}" != yes ;;
    *) exit 1 ;;
esac
"#;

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
    let mut f = InstallerFixture::new_shell()?;
    f.env.remove("GITHUB_REPOSITORY");
    vlie_test_support::copy_executable(
        repo_root()?.join("install.sh"),
        f.assets.join("install.sh"),
    )?;
    f.stub("gh", DRAFT_GH)?;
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
    let log = fs::read_to_string(&f.log)?;
    assert!(
        log.contains("release download v1.2.3 --repo vlie-dev/vlie --pattern install.sh"),
        "{log}"
    );
    assert!(log.contains("attestation verify"), "{log}");
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_reads_the_draft_of_the_named_repository() -> Result<()> {
    let mut f = InstallerFixture::new_shell()?;
    f.env
        .insert("GITHUB_REPOSITORY".to_owned(), "octo/vlie".into());
    // The installer of another repository's draft decides where it downloads from.
    write_executable(f.assets.join("install.sh"), "#!/bin/sh\nexit 1\n")?;
    f.stub("gh", DRAFT_GH)?;
    for (arguments, repository) in [
        (vec!["1.2.3"], "octo/vlie"),
        (vec!["--repo", "me/fork", "1.2.3"], "me/fork"),
    ] {
        fs::write(&f.log, "")?;
        Command::new(crate::xtask())
            .arg("installer-smoke")
            .args(&arguments)
            .env_clear()
            .envs(&f.env)
            .output()?;
        let log = fs::read_to_string(&f.log)?;
        assert!(
            log.contains(&format!("release download v1.2.3 --repo {repository} ")),
            "{arguments:?}: {log}"
        );
    }
    Ok(())
}

#[test]
fn installers_xtask_installer_smoke_container_gets_verified_assets_and_no_token() -> Result<()> {
    let mut f = InstallerFixture::new_shell()?;
    f.env.remove("GITHUB_REPOSITORY");
    f.env.insert("GITHUB_TOKEN".to_owned(), "fixture".into());
    f.archive_platform = match std::env::consts::ARCH {
        "aarch64" => "linux-arm64-musl".to_owned(),
        _ => "linux-x64-musl".to_owned(),
    };
    f.publish("1.2.3")?;
    write_executable(f.assets.join("install.sh"), "#!/bin/sh\n")?;
    f.stub("gh", DRAFT_GH)?;
    let docker_log = f.root.join("docker.log");
    f.env
        .insert("DOCKER_LOG".to_owned(), docker_log.clone().into_os_string());
    f.stub(
        "docker",
        r#"
{
    echo "arguments: $*"
    echo "tokens: ${GH_TOKEN:-}${GITHUB_TOKEN:-}"
    for argument in "$@"; do
        case "$argument" in *:/dist:ro) echo "assets:" $(ls "${argument%:/dist:ro}") ;; esac
    done
} > "$DOCKER_LOG"
"#,
    )?;
    let run = |f: &InstallerFixture| -> Result<Output> {
        Ok(Command::new(crate::xtask())
            .args(["installer-smoke", "--container", "alpine:test"])
            .arg("--container-xtask")
            .arg(f.bin.join("docker"))
            .arg("1.2.3")
            .env_clear()
            .envs(&f.env)
            .output()?)
    };
    let res = run(&f)?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let log = fs::read_to_string(&docker_log)?;
    assert!(
        log.contains("arguments: run --rm --network none "),
        "{log}"
    );
    assert!(
        log.contains(" alpine:test xtask installer-smoke --assets /dist 1.2.3\n"),
        "{log}"
    );
    assert!(log.contains("tokens: \n"), "{log}");
    assert!(!log.contains("TOKEN"), "{log}");
    assert!(
        log.contains(&format!(
            "assets: SHA256SUMS install.sh vlie-1.2.3-{}.tar.gz\n",
            f.archive_platform
        )),
        "{log}"
    );
    let requests = fs::read_to_string(&f.log)?;
    assert!(
        requests.contains(
            "--signer-workflow vlie-dev/vlie/.github/workflows/release.yml \
             --source-ref refs/tags/v1.2.3"
        ),
        "{requests}"
    );

    fs::remove_file(&docker_log)?;
    f.env.insert("FAIL_ATTESTATION".to_owned(), "yes".into());
    let res = run(&f)?;
    assert!(!res.status.success());
    assert!(
        String::from_utf8_lossy(&res.stderr).contains("attestation verification failed"),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(!docker_log.exists(), "an unverified archive must not run");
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
