// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which published build an installer selects, and the checksum it holds it to.

use std::fs;
use std::process::{Command, Output};

use anyhow::{Context, Result};
use vlie_test_support::write_executable;

use super::InstallerFixture;
use crate::support::sha256_hex;

/// Two nightly builds before, between and after versioned releases, in the
/// layout the GitHub API answers with.
const MIXED_FEED: &str = r#"[
  {
    "tag_name": "nightly-20261229",
    "draft": false,
    "prerelease": true,
    "assets": [ { "name": "SHA256SUMS", "size": 10 } ]
  },
  {
    "tag_name": "v1.2.3",
    "draft": false,
    "prerelease": false,
    "assets": []
  },
  {
    "tag_name": "nightly-20261230",
    "draft": false,
    "prerelease": true,
    "assets": []
  }
]
"#;

/// The letters and digits of `text` in lower case, because PowerShell wraps an
/// error message at the terminal width and starts it with a capital letter.
fn folded(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub(super) fn assert_refused(output: &Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "accepted, expected: {message}");
    assert!(folded(&stderr).contains(&folded(message)), "{stderr}");
}

pub(super) fn assert_installed(
    fixture: &InstallerFixture,
    output: &Output,
    version: &str,
) -> Result<()> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let client = Command::new(fixture.destination.join("vlie"))
        .arg("version")
        .output()?;
    assert_eq!(
        String::from_utf8_lossy(&client.stdout).trim(),
        format!("vlie {version}")
    );
    Ok(())
}

pub(super) fn requests(fixture: &InstallerFixture) -> Result<String> {
    Ok(fs::read_to_string(&fixture.log)?)
}

pub(super) type Make = fn() -> Result<Option<InstallerFixture>>;

pub(super) fn shell() -> Result<Option<InstallerFixture>> {
    InstallerFixture::new_shell().map(Some)
}

fn default_selects_the_greatest_published_version(make: Make) -> Result<()> {
    for (feed, expected) in [
        // Numbers compare as numbers, and nightly builds don't count.
        (
            r#"[{"tag_name":"nightly-20261230","draft":false},{"tag_name":"v0.0.9-pre-alpha","draft":false},{"tag_name":"v0.0.10-pre-alpha","draft":false},{"tag_name":"v0.0.2","draft":false}]"#,
            "0.0.10-pre-alpha",
        ),
        // A final release follows each of its stages.
        (
            r#"[{"tag_name":"v0.1.0-rc","draft":false},{"tag_name":"v0.1.0","draft":false},{"tag_name":"v0.1.0-beta","draft":false}]"#,
            "0.1.0",
        ),
        (
            r#"[{"tag_name":"v0.1.0-alpha","draft":false},{"tag_name":"v0.1.0-rc","draft":false},{"tag_name":"v0.1.0-beta","draft":false}]"#,
            "0.1.0-rc",
        ),
        // A draft and a tag that is no version are skipped in any field order.
        (
            r#"[{"draft":true,"tag_name":"v9.0.0"},{"tag_name":"v8.0.0","draft":true},{"tag_name":"v7.0.0-rc.1","draft":false},{"tag_name":"vscode-9.9.9","draft":false},{"draft":false,"tag_name":"v1.0.0"}]"#,
            "1.0.0",
        ),
        // Text and nested objects that look like a release are not one.
        (
            r#"[ {"body" : "a \"quote\", \"tag_name\": \"v9.9.9\", \"draft\": false}, {\\",
                  "assets":[{"tag_name":"v9.9.8","draft":true,"name":"},{"}],
                  "author" : { "tag_name":"v9.9.7" }
                  , "prerelease":true ,"draft"
                  :
                  false,"tag_name"
                  :
                  "v1.4.0" , "name": "\\\\\"" } ,
                {"tag_name":"v1.3.0","draft":false,"body":null,"id":12}]"#,
            "1.4.0",
        ),
    ] {
        let Some(mut f) = make()? else {
            return Ok(());
        };
        fs::write(&f.feed, feed)?;
        f.publish(expected)?;
        for args in [&[][..], &["--channel", "release"]] {
            let res = f.install(args)?;
            assert_installed(&f, &res, expected)?;
        }
        let log = requests(&f)?;
        assert!(
            log.contains(&format!("release download v{expected} ")),
            "{log}"
        );
        assert!(
            log.contains(&format!(
                "/.github/workflows/release.yml --source-ref refs/tags/v{expected}"
            )),
            "{log}"
        );
    }
    Ok(())
}

fn nightly_channel_installs_the_newest_or_the_named_build(make: Make) -> Result<()> {
    for (args, tag) in [
        (&["--channel", "nightly"][..], "nightly-20261230"),
        (&["--version", "nightly-20261229"], "nightly-20261229"),
        (
            &["--channel", "nightly", "--version", "nightly-20261229"],
            "nightly-20261229",
        ),
    ] {
        for authenticated in [true, false] {
            let Some(mut f) = make()? else {
                return Ok(());
            };
            fs::write(&f.feed, MIXED_FEED)?;
            f.publish("1.3.0-pre-alpha")?;
            // Other platforms and file types share the list of checksums.
            let sums = f.assets.join("SHA256SUMS");
            let own = fs::read_to_string(&sums)?;
            let other = "0".repeat(64);
            fs::write(
                &sums,
                format!(
                    "{other}  vlie-1.3.0-pre-alpha-win32-x65.zip\n{own}\
                     {other}  vlie-1.3.0-pre-alpha-{}.tar.gz.cdx.json\n",
                    f.archive_platform
                ),
            )?;
            if !authenticated {
                f.env.remove("GH_TOKEN");
            }
            let res = f.install(args)?;
            assert_installed(&f, &res, "1.3.0-pre-alpha")?;
            let stdout = String::from_utf8_lossy(&res.stdout);
            assert!(
                stdout.contains(&format!("Vlie 1.3.0-pre-alpha ({tag})")),
                "{stdout}"
            );
            let log = requests(&f)?;
            let download = if authenticated {
                format!("release download {tag} ")
            } else {
                format!("/releases/download/{tag}/vlie-1.3.0-pre-alpha-")
            };
            assert!(log.contains(&download), "{log}");
            assert!(
                log.contains("/.github/workflows/nightly.yml --source-ref refs/heads/main"),
                "{log}"
            );
            assert_eq!(
                log.contains("api.github.com"),
                !args.contains(&"--version"),
                "a named build needs no release list: {log}"
            );
        }
    }
    Ok(())
}

fn nightly_downgrade_needs_the_named_build(make: Make) -> Result<()> {
    let Some(mut f) = make()? else {
        return Ok(());
    };
    fs::write(&f.feed, MIXED_FEED)?;
    f.publish("1.3.0-pre-alpha")?;
    fs::create_dir_all(&f.destination)?;
    write_executable(
        f.destination.join("vlie"),
        "#!/bin/sh\necho 'vlie 1.3.0-rc'\n",
    )?;
    assert_refused(
        &f.install(&["--channel", "nightly"])?,
        "refusing downgrade from 1.3.0-rc to 1.3.0-pre-alpha; specify --version nightly-20261230",
    );
    let res = f.install(&["--version", "nightly-20261230"])?;
    assert_installed(&f, &res, "1.3.0-pre-alpha")
}

fn wrong_selections_are_refused(make: Make) -> Result<()> {
    let Some(f) = make()? else {
        return Ok(());
    };
    let date = "use nightly-YYYYMMDD";
    let contradiction = "contradicts --version";
    for (args, message) in [
        (&["--channel", "weekly"][..], "unknown channel: weekly"),
        (&["--channel"], "missing channel"),
        (&["--version", "nightly-2026123"], date),
        (&["--version", "nightly-20261301"], date),
        (&["--version", "nightly-20261232"], date),
        (&["--version", "nightly-latest"], date),
        (&["--version", "nightly"], "invalid release version"),
        (
            &["--channel", "nightly", "--version", "1.2.3"],
            contradiction,
        ),
        (
            &["--version", "nightly-20261230", "--channel", "release"],
            contradiction,
        ),
        // The fixture has published no nightly build.
        (&["--channel", "nightly"], "no nightly build is published"),
    ] {
        assert_refused(&f.install(args)?, message);
    }
    fs::write(
        &f.feed,
        r#"[{"tag_name":"nightly-20261230","draft":false}]"#,
    )?;
    assert_refused(&f.install(&[])?, "no release is published");
    fs::write(
        f.assets.join("SHA256SUMS"),
        format!("{}  vlie-1.3.0-haiku-x64.tar.gz\n", "0".repeat(64)),
    )?;
    assert_refused(
        &f.install(&["--version", "nightly-20261230"])?,
        "nightly-20261230 has no archive for",
    );
    assert!(!f.destination.exists());
    Ok(())
}

fn checksum_record_names_the_whole_archive(make: Make) -> Result<()> {
    let Some(f) = make()? else {
        return Ok(());
    };
    let name = f
        .archive
        .file_name()
        .and_then(|name| name.to_str())
        .context("archive file name")?;
    let digest = sha256_hex(&f.archive)?;
    let sums = f.assets.join("SHA256SUMS");
    let lookalikes = [
        format!("{digest}  {name}.cdx.json\n"),
        format!("{digest}  old-{name}\n"),
        format!("{digest}  {}\n", name.replacen("1.2.3", "1x2.3", 1)),
        format!("{digest}  {name} copy\n"),
        format!("{digest} *{name}\n"),
        format!("{}  {name}\n", &digest[1..]),
    ];
    for record in &lookalikes {
        fs::write(&sums, record)?;
        assert_refused(
            &f.install(&["--version", "1.2.3"])?,
            "missing or invalid checksum for",
        );
    }
    fs::write(&sums, format!("{digest}  {name}\n").repeat(2))?;
    assert_refused(
        &f.install(&["--version", "1.2.3"])?,
        "missing or invalid checksum for",
    );
    assert!(!f.destination.exists());

    let wrong = lookalikes.concat().replace(&digest, &"0".repeat(64));
    fs::write(&sums, format!("{wrong}{digest}  {name}\n"))?;
    let res = f.install(&["--version", "1.2.3"])?;
    assert_installed(&f, &res, "1.2.3")
}

fn local_nightly_assets_install_offline(make: Make) -> Result<()> {
    let Some(mut f) = make()? else {
        return Ok(());
    };
    f.publish("1.3.0-pre-alpha")?;
    let assets = f.assets.to_str().context("assets path")?;
    let res = f.install(&["--assets", assets, "--version", "nightly-20261230"])?;
    assert_installed(&f, &res, "1.3.0-pre-alpha")?;
    assert_eq!(requests(&f)?, "");
    Ok(())
}

const CASES: [fn(Make) -> Result<()>; 6] = [
    default_selects_the_greatest_published_version,
    nightly_channel_installs_the_newest_or_the_named_build,
    nightly_downgrade_needs_the_named_build,
    wrong_selections_are_refused,
    checksum_record_names_the_whole_archive,
    local_nightly_assets_install_offline,
];

#[test]
fn installers_shell_channels() -> Result<()> {
    CASES.iter().try_for_each(|case| case(shell))
}

#[test]
fn installers_powershell_channels() -> Result<()> {
    CASES
        .iter()
        .try_for_each(|case| case(InstallerFixture::new_powershell))
}
