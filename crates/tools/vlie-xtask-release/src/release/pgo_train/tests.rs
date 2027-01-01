// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn empty_filter() -> FilterArgs {
    FilterArgs {
        bolt: false,
        half: false,
        language: None,
        project: None,
    }
}

#[test]
fn selected_respects_filters_and_rejects_unknown_project() -> Result<()> {
    let expected_counts = [
        (None, false, false, 30),
        (None, true, false, 15),
        (None, false, true, 9),
        (None, true, true, 4),
        (Some(Language::Java), false, false, 10),
        (Some(Language::Java), true, false, 5),
        (Some(Language::Java), false, true, 3),
        (Some(Language::Java), true, true, 1),
        (Some(Language::Kotlin), false, false, 10),
        (Some(Language::Kotlin), true, false, 5),
        (Some(Language::Kotlin), false, true, 3),
        (Some(Language::Kotlin), true, true, 1),
        (Some(Language::Mixed), false, false, 10),
        (Some(Language::Mixed), true, false, 5),
        (Some(Language::Mixed), false, true, 3),
        (Some(Language::Mixed), true, true, 2),
    ];
    for (language, half, bolt, count) in expected_counts {
        let filter = FilterArgs {
            bolt,
            half,
            language,
            project: None,
        };
        assert_eq!(
            selected(&filter)?.len(),
            count,
            "language={language:?} half={half} bolt={bolt}"
        );
    }

    let mut half_bolt = empty_filter();
    half_bolt.half = true;
    half_bolt.bolt = true;
    assert_eq!(
        selected(&half_bolt)?,
        vec!["vavr", "kotlin-result", "jackson-module-kotlin", "moshi"]
    );

    for (language, half, bolt, project) in [
        (None, false, false, "not-a-project"),
        (None, false, true, "hikaricp"),
        (Some(Language::Kotlin), false, false, "jsoup"),
        (None, true, false, "jsoup"),
    ] {
        let filter = FilterArgs {
            bolt,
            half,
            language,
            project: Some(project.to_owned()),
        };
        let err = selected(&filter).unwrap_err();
        assert!(
            err.to_string()
                .contains(&format!("{project} isn't a training project"))
        );
    }
    Ok(())
}

#[test]
fn trainer_env_returns_only_training_overrides() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("vlied");
    fs::write(&binary, b"")?;
    let profiles = dir.path().join("profiles");
    let cache = dir.path().join("cache");
    let args = RunArgs {
        binary: binary.clone(),
        profiles: Some(profiles.clone()),
        parallel: true,
        static_profile: None,
        merge_fdata: None,
        filter: empty_filter(),
    };
    let trainer = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args)?;
    let env = trainer.env(Scenario::Lsp, &cache)?;
    let expected_profile = trainer
        .profiles
        .as_ref()
        .context("profiles resolved")?
        .join("lsp")
        .join("vlie-%m.profraw")
        .into_os_string();
    assert_eq!(
        env,
        vec![
            ("XDG_CACHE_HOME", cache.as_os_str().to_os_string()),
            ("LOCALAPPDATA", cache.as_os_str().to_os_string()),
            ("VLIE_NO_DAEMON", OsString::from("1")),
            ("VLIE_JOBS", OsString::from("1")),
            ("LLVM_PROFILE_FILE", expected_profile),
        ]
    );
    assert!(profiles.join("lsp").is_dir());

    let serial_args = RunArgs {
        binary,
        profiles: None,
        parallel: false,
        static_profile: None,
        merge_fdata: None,
        filter: empty_filter(),
    };
    let serial = Trainer::new(
        dir.path().to_path_buf(),
        dir.path().to_path_buf(),
        &serial_args,
    )?;
    assert_eq!(
        serial.env(Scenario::Cli, &cache)?,
        vec![
            ("XDG_CACHE_HOME", cache.as_os_str().to_os_string()),
            ("LOCALAPPDATA", cache.as_os_str().to_os_string()),
            ("VLIE_NO_DAEMON", OsString::from("1")),
        ]
    );
    Ok(())
}

#[test]
fn trainer_rejects_static_profile_without_merge_fdata() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("vlied");
    fs::write(&binary, b"")?;
    let args = RunArgs {
        binary,
        profiles: None,
        parallel: false,
        static_profile: Some(dir.path().join("profile.fdata")),
        merge_fdata: None,
        filter: empty_filter(),
    };
    let Err(err) = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args) else {
        bail!("expected missing --merge-fdata to fail");
    };
    assert!(
        err.to_string()
            .contains("--static-profile requires --merge-fdata")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_running_binary_is_found_by_its_literal_path() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // Each of these characters means something else in a pattern.
    let folder = dir.path().join(r"a+b (1) [x] {2} c*d? e|f ^g$ h\i");
    fs::create_dir(&folder)?;
    let binary = folder.join("vlied");
    vlie_test_support::write_executable(&binary, "#!/bin/sh\nread -r line\n")?;
    let pgrep = Path::new("pgrep");
    let nobody = BTreeSet::new();
    assert!(!runs(pgrep, &binary, &nobody)?);

    let mut child = Command::new(&binary).stdin(Stdio::piped()).spawn()?;
    let found = runs(pgrep, &binary, &nobody);
    let callers = BTreeSet::from([child.id().to_string()]);
    let others = runs(pgrep, &binary, &callers);
    drop(child.stdin.take());
    child.wait()?;
    assert!(found?);
    assert!(!others?, "a caller doesn't count");
    assert!(!runs(pgrep, &binary, &nobody)?);
    Ok(())
}

/// The writer ends after the run that it belongs to, however long it takes.
#[cfg(unix)]
#[test]
fn the_profile_is_complete_once_its_writer_has_ended() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile.fdata");
    let mut writer = Command::new("sh")
        .args([
            "-c",
            "printf half > \"$1\"; read -r line; printf ' done' >> \"$1\"",
            "sh",
        ])
        .arg(&profile)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut looks = 0;
    let waited = wait_for_writer(&profile, TIMEOUT, Duration::from_millis(1), || {
        looks += 1;
        // The writer can exit as soon as stdin closes. Observe it first
        // so the third poll still sees it running.
        let running = writer.try_wait()?.is_none();
        if looks == 3 {
            drop(writer.stdin.take());
        }
        Ok(running)
    })?;
    assert!(
        looks > 3,
        "expected another poll after releasing the writer"
    );
    assert!(waited < TIMEOUT);
    assert_eq!(fs::read_to_string(&profile)?, "half done");
    Ok(())
}

#[test]
fn an_already_finished_writer_needs_only_one_poll() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile.fdata");
    let mut looks = 0;
    wait_for_writer(&profile, Duration::ZERO, Duration::ZERO, || {
        looks += 1;
        Ok(false)
    })?;
    assert_eq!(looks, 1);
    Ok(())
}

#[test]
fn a_writer_that_never_ends_is_reported_with_its_time_and_profile() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile.fdata");
    let failure = |profile: &Path| {
        let result = wait_for_writer(profile, Duration::ZERO, Duration::ZERO, || Ok(true));
        result.map_err(|error| error.to_string())
    };
    assert_eq!(
        failure(&profile).unwrap_err(),
        "the BOLT profile writer still runs after 0 s and has written no profile"
    );
    fs::write(&profile, "12345")?;
    assert!(
        failure(&profile)
            .unwrap_err()
            .ends_with("0 s and has written a profile of 5 bytes")
    );
    // A failed look isn't the end of the writer.
    let look = || bail!("pgrep failed");
    assert!(wait_for_writer(&profile, TIMEOUT, Duration::ZERO, look).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_exit_status_1_of_pgrep_means_that_nothing_runs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = Path::new("/vlied");
    let nobody = BTreeSet::new();
    let pgrep = dir.path().join("pgrep");
    assert!(runs(&pgrep, binary, &nobody).is_err(), "no pgrep");
    for (body, expected) in [
        ("echo 7; exit 0", Some(true)),
        ("exit 1", Some(false)),
        ("echo 'regex error' >&2; exit 2", None),
        ("exit 3", None),
        ("kill -9 $$", None),
    ] {
        vlie_test_support::write_executable(&pgrep, format!("#!/bin/sh\n{body}\n"))?;
        match (runs(&pgrep, binary, &nobody), expected) {
            (Ok(found), Some(expected)) => assert_eq!(found, expected, "{body}"),
            (Err(error), None) => {
                assert!(
                    error.to_string().contains("pgrep failed"),
                    "{body}: {error}"
                );
            }
            (result, _) => bail!("{body}: {result:?}"),
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn trainer_command_inherits_parent_env_and_applies_overrides() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path().join("env.out");
    let binary = dir.path().join("vlied");
    vlie_test_support::write_executable(
        &binary,
        format!(
            "#!/bin/sh\nprintf 'PATH=%s\\nXDG=%s\\nLOCAL=%s\\nNOD=%s\\nJOBS=%s\\nPROF=%s\\n' \
             \"$PATH\" \"$XDG_CACHE_HOME\" \"$LOCALAPPDATA\" \"$VLIE_NO_DAEMON\" \"$VLIE_JOBS\" \"$LLVM_PROFILE_FILE\" > \"{}\"\n",
            out.display()
        ),
    )?;
    let profiles = dir.path().join("profiles");
    let cache = dir.path().join("cache");
    let args = RunArgs {
        binary,
        profiles: Some(profiles),
        parallel: true,
        static_profile: None,
        merge_fdata: None,
        filter: empty_filter(),
    };
    let trainer = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args)?;
    let env = trainer.env(Scenario::Cli, &cache)?;
    assert!(trainer.command(&env, ["check"], &[0]).is_ok());
    let recorded = fs::read_to_string(&out)?;
    let parent_path = std::env::var("PATH").unwrap_or_default();
    assert!(recorded.contains(&format!("PATH={parent_path}\n")));
    assert!(recorded.contains(&format!("XDG={}\n", cache.display())));
    assert!(recorded.contains(&format!("LOCAL={}\n", cache.display())));
    assert!(recorded.contains("NOD=1\n"));
    assert!(recorded.contains("JOBS=1\n"));
    assert!(recorded.contains("vlie-%m.profraw\n"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn trainer_command_detects_usage_outside_log_tail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("vlied");
    // Emit "usage: vlie" followed by >5000 bytes of padding and exit 0 so
    // only full-log inspection catches the usage error.
    vlie_test_support::write_executable(
        &binary,
        "#!/bin/sh\nprintf 'usage: vlie check [OPTIONS]\\n' >&2\n\
         head -c 5000 /dev/zero | tr '\\0' 'x' >&2\nexit 0\n",
    )?;
    let args = RunArgs {
        binary,
        profiles: None,
        parallel: false,
        static_profile: None,
        merge_fdata: None,
        filter: empty_filter(),
    };
    let trainer = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args)?;
    let env = trainer.env(Scenario::Cli, dir.path())?;
    let Err(TrainError::Failure(err)) = trainer.command(&env, ["check"], &[0, 1]) else {
        bail!("expected usage output outside log tail to fail");
    };
    assert!(err.to_string().contains("check exited 0"), "{err:#}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn trainer_retries_and_exhausts_unusable_static_bolt_profiles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project_root = dir.path().join("demo");
    fs::create_dir_all(&project_root)?;
    let static_profile = dir.path().join("profile.fdata");
    let counter = dir.path().join("count");

    let binary = dir.path().join("vlied");
    vlie_test_support::write_executable(
        &binary,
        format!(
            "#!/bin/sh\necho data > \"{}\"\nexit 0\n",
            static_profile.display()
        ),
    )?;

    // Succeed starting on the 3rd merge-fdata validation (attempt 3 of the scenario).
    let merge_retry = dir.path().join("merge-retry");
    vlie_test_support::write_executable(
        &merge_retry,
        format!(
            "#!/bin/sh\nn=0\n[ -f \"{c}\" ] && n=$(cat \"{c}\")\nn=$((n + 1))\necho \"$n\" > \"{c}\"\n\
             [ \"$n\" -ge 3 ]\n",
            c = counter.display()
        ),
    )?;

    let mut bolt_filter = empty_filter();
    bolt_filter.bolt = true;
    let retry_args = RunArgs {
        binary: binary.clone(),
        profiles: None,
        parallel: false,
        static_profile: Some(static_profile.clone()),
        merge_fdata: Some(merge_retry),
        filter: bolt_filter.clone(),
    };
    let trainer = Trainer::new(
        dir.path().to_path_buf(),
        dir.path().to_path_buf(),
        &retry_args,
    )?;
    trainer.scenario(&project_root, &[], Scenario::Cli)?;
    // Cold and warm starts on attempt 3 produced .1 and .2 after attempts 1 and 2 were retried.
    assert!(dir.path().join("profile.fdata.1").is_file());
    assert!(dir.path().join("profile.fdata.2").is_file());
    assert_eq!(fs::read_to_string(&counter)?.trim(), "4");

    // Now always reject the profile: must exhaust 3 attempts and fail cleanly.
    let merge_fail = dir.path().join("merge-fail");
    vlie_test_support::write_executable(&merge_fail, "#!/bin/sh\nexit 1\n")?;
    let fail_args = RunArgs {
        binary,
        profiles: None,
        parallel: false,
        static_profile: Some(static_profile.clone()),
        merge_fdata: Some(merge_fail),
        filter: bolt_filter,
    };
    let failing = Trainer::new(
        dir.path().to_path_buf(),
        dir.path().to_path_buf(),
        &fail_args,
    )?;
    let err = failing
        .scenario(&project_root, &[], Scenario::Cli)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("demo, cli: BOLT wrote no usable profile"),
        "{err:#}"
    );
    assert!(!static_profile.exists());
    Ok(())
}

/// A server that refuses anything but a rename trains nothing, for instance
/// one that isn't indexed yet.
#[cfg(unix)]
#[test]
fn only_a_rename_may_be_refused() -> Result<()> {
    use crate::release::server::{Framing, JsonRpcServer};

    let script = r#"while read -r request; do
  id=${request#*\"id\":}
  printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32803,"message":"no"}}\n' "${id%%[,\}]*}"
done"#;
    let mut server = JsonRpcServer::spawn(
        std::ffi::OsStr::new("/bin/sh"),
        ["-c", script],
        &[],
        Framing::NewlineDelimited,
        TIMEOUT,
    )?;
    for (method, accepted) in [
        ("textDocument/prepareRename", true),
        ("textDocument/rename", true),
        ("textDocument/references", false),
        ("textDocument/hover", false),
        ("shutdown", false),
    ] {
        let answer = scenarios::ask(&mut server, method, &serde_json::json!({}));
        assert_eq!(answer.is_ok(), accepted, "{method}: {answer:?}");
    }
    Ok(())
}
