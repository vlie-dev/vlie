// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an installer takes from its environment: the default directory, the
//! token for the release list, and the client that is already installed.

use std::fs;

use anyhow::Result;
use vlie_test_support::write_executable;

use super::channels::{Make, assert_installed, assert_refused, requests, shell};
use super::{Flavor, InstallerFixture};

const LIST: &str = "https://api.github.com/repos/vlie-dev/vlie/releases?per_page=30";

fn only_the_default_directory_needs_a_home(make: Make) -> Result<()> {
    let Some(mut f) = make()? else {
        return Ok(());
    };
    f.env.remove("HOME");
    let help = f.installer()?.arg("--help").output()?;
    let stderr = String::from_utf8_lossy(&help.stderr);
    assert!(help.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("--channel release|nightly"));

    // PowerShell can choose a home of its own.
    if matches!(f.flavor, Flavor::Shell) {
        let res = f.installer()?.args(["--version", "1.2.3"]).output()?;
        assert_refused(&res, "HOME is not set; specify --dir");
    }
    let res = f.install(&["--version", "1.2.3"])?;
    assert_installed(&f, &res, "1.2.3")
}

/// The lines of the log that name a token that was sent.
fn sent(fixture: &InstallerFixture) -> Result<Vec<String>> {
    let log = requests(fixture)?;
    let sent = log.lines().filter(|line| line.starts_with("sent "));
    Ok(sent.map(str::to_owned).collect())
}

fn only_the_release_list_gets_the_token(make: Make) -> Result<()> {
    for (variable, status) in [
        ("GH_TOKEN", "200"),
        ("GITHUB_TOKEN", "200"),
        // GitHub refuses the token, or the repository has moved.
        ("GH_TOKEN", "401"),
        ("GH_TOKEN", "301"),
    ] {
        let Some(mut f) = make()? else {
            return Ok(());
        };
        f.env.remove("GH_TOKEN");
        f.env.insert(variable.to_owned(), "secret".into());
        f.env.insert("TOKEN_STATUS".to_owned(), status.into());
        let res = f.install(&[])?;
        assert_installed(&f, &res, "1.2.3")?;
        // The user's configuration of curl can name addresses of its own.
        let with = match f.flavor {
            Flavor::Shell => " and no configuration",
            _ => "",
        };
        assert_eq!(
            sent(&f)?,
            [format!(
                "sent Bearer secret to {LIST}, following no redirect{with}"
            )],
            "{variable} {status}"
        );
        // A call without the token follows a failed one, and only then.
        let calls = requests(&f)?.lines().filter(|line| *line == LIST).count();
        assert_eq!(calls, if status == "200" { 1 } else { 2 }, "{status}");
    }
    let Some(mut f) = make()? else {
        return Ok(());
    };
    f.env.remove("GH_TOKEN");
    let res = f.install(&[])?;
    assert_installed(&f, &res, "1.2.3")?;
    assert!(sent(&f)?.is_empty());
    Ok(())
}

/// `gh` refuses a token that has expired, also for what everyone can read.
fn a_refused_token_does_not_block_a_public_release(make: Make) -> Result<()> {
    let Some(mut f) = make()? else {
        return Ok(());
    };
    f.env.insert("TOKEN_STATUS".to_owned(), "401".into());
    f.env.insert("GH_REFUSED".to_owned(), "yes".into());
    let res = f.install(&[])?;
    assert_installed(&f, &res, "1.2.3")?;
    let log = requests(&f)?;
    let address = "https://github.com/vlie-dev/vlie/releases/download/v1.2.3/SHA256SUMS";
    assert!(log.lines().any(|line| line == address), "{log}");
    Ok(())
}

fn an_unusable_client_is_named_and_can_be_replaced(make: Make) -> Result<()> {
    for client in [
        &b"\x7fELF for another machine"[..],
        b"#!/bin/sh\nexit 3\n",
        b"#!/bin/sh\necho 'something else'\n",
    ] {
        let Some(f) = make()? else {
            return Ok(());
        };
        fs::create_dir_all(&f.destination)?;
        let path = f.destination.join("vlie");
        write_executable(&path, client)?;
        let res = f.install(&[])?;
        assert_refused(&res, "cannot identify installed version of");
        assert_refused(&res, "specify --version 1.2.3");
        assert_eq!(fs::read(&path)?, client);
        let res = f.install(&["--version", "1.2.3"])?;
        assert_installed(&f, &res, "1.2.3")?;
    }
    Ok(())
}

fn a_directory_is_no_installed_client(make: Make) -> Result<()> {
    let Some(f) = make()? else {
        return Ok(());
    };
    fs::create_dir_all(f.destination.join("vlie"))?;
    assert_refused(&f.install(&[])?, "installation target is a directory");
    assert!(!f.destination.join("vlied").exists());
    Ok(())
}

const CASES: [fn(Make) -> Result<()>; 5] = [
    only_the_default_directory_needs_a_home,
    only_the_release_list_gets_the_token,
    a_refused_token_does_not_block_a_public_release,
    an_unusable_client_is_named_and_can_be_replaced,
    a_directory_is_no_installed_client,
];

#[test]
fn installers_shell_environment() -> Result<()> {
    CASES.iter().try_for_each(|case| case(shell))
}

#[test]
fn installers_powershell_environment() -> Result<()> {
    CASES
        .iter()
        .try_for_each(|case| case(InstallerFixture::new_powershell))
}

/// curl reads the token from a configuration, where a quote and a new line
/// would start another option.
#[test]
fn installers_shell_keeps_an_odd_token_out_of_the_configuration_of_curl() -> Result<()> {
    let mut f = InstallerFixture::new_shell()?;
    let odd = "a\"\nurl = \"https://example.invalid";
    f.env.insert("GH_TOKEN".to_owned(), odd.into());
    let res = f.install(&[])?;
    assert_installed(&f, &res, "1.2.3")?;
    assert!(sent(&f)?.is_empty());
    Ok(())
}
