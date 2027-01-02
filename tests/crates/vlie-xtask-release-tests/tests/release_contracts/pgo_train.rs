// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::ports::{ScriptedCommands, output};
use anyhow::{Context as _, Result, bail};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_release::release::pgo_train::*;

fn fixture() -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    files.put_file("/vlied", "binary");
    files.set_executable(Path::new("/vlied")).unwrap();
    files
}

fn trainer(files: &dyn FileSystem, args: &RunArgs) -> Result<Trainer> {
    Trainer::with_files(
        "/repo".into(),
        "/corpus".into(),
        args,
        files,
        Path::new("/"),
        BTreeSet::new,
    )
}

fn static_args() -> RunArgs {
    RunArgs {
        binary: "/vlied".into(),
        static_profile: Some("/profile.fdata".into()),
        merge_fdata: Some("merge-fdata".into()),
        filter: FilterArgs {
            bolt: true,
            ..FilterArgs::default()
        },
        ..RunArgs::default()
    }
}

struct Clock {
    now: std::time::Instant,
}
impl Clock {
    fn new() -> Self {
        Self {
            now: std::time::Instant::now(),
        }
    }
}
impl WriterClock for Clock {
    fn now(&self) -> std::time::Instant {
        self.now
    }
    fn sleep(&mut self, pause: Duration) {
        self.now += pause;
    }
}

fn empty_filter() -> FilterArgs {
    FilterArgs {
        bolt: false,
        half: false,
        language: None,
        project: None,
    }
}

#[test]
fn trainer_env_returns_only_training_overrides() -> Result<()> {
    let mut files = fixture();
    let cache = Path::new("/cache");
    let args = RunArgs {
        binary: "/vlied".into(),
        profiles: Some("profiles".into()),
        parallel: true,
        ..RunArgs::default()
    };
    let trainer = trainer(&files, &args)?;
    let env = trainer.env_with(&mut files, Scenario::Lsp, cache)?;
    assert_eq!(
        env,
        vec![
            ("XDG_CACHE_HOME", cache.as_os_str().to_owned()),
            ("LOCALAPPDATA", cache.as_os_str().to_owned()),
            ("VLIE_NO_DAEMON", OsString::from("1")),
            ("VLIE_JOBS", OsString::from("1")),
            (
                "LLVM_PROFILE_FILE",
                OsString::from("/profiles/lsp/vlie-%m.profraw")
            ),
        ]
    );
    assert!(files.is_dir(Path::new("/profiles/lsp")));
    let args = RunArgs {
        binary: "/vlied".into(),
        ..RunArgs::default()
    };
    let serial = Trainer::with_files(
        "/repo".into(),
        "/corpus".into(),
        &args,
        &files,
        Path::new("/"),
        || panic!("no caller lookup"),
    )?;
    assert_eq!(
        serial.env_with(&mut files, Scenario::Cli, cache)?,
        vec![
            ("XDG_CACHE_HOME", cache.as_os_str().to_owned()),
            ("LOCALAPPDATA", cache.as_os_str().to_owned()),
            ("VLIE_NO_DAEMON", OsString::from("1")),
        ]
    );
    Ok(())
}

#[test]
fn trainer_rejects_static_profile_without_merge_fdata() -> Result<()> {
    let files = fixture();
    let mut args = static_args();
    args.merge_fdata = None;
    let Err(err) = trainer(&files, &args) else {
        bail!("expected missing --merge-fdata to fail")
    };
    assert!(
        err.to_string()
            .contains("--static-profile requires --merge-fdata")
    );
    let mut args = static_args();
    args.parallel = true;
    assert!(trainer(&files, &args).is_err());
    args.parallel = false;
    args.profiles = Some("/profiles".into());
    assert!(trainer(&files, &args).is_err());
    args.static_profile = None;
    assert!(trainer(&files, &args).is_err());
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
#[test]
fn the_profile_is_complete_once_its_writer_has_ended() -> Result<()> {
    let mut clock = Clock::new();
    let mut files = fixture();
    files.put_file("/profile.fdata", "half done");
    let states = [true, true, true, false];
    let mut looks = 0;
    let waited = wait_for_writer_with(
        &files,
        &mut clock,
        Path::new("/profile.fdata"),
        TIMEOUT,
        Duration::from_secs(3),
        || {
            let state = states[looks];
            looks += 1;
            Ok(state)
        },
    )?;
    assert_eq!(looks, 4);
    assert_eq!(waited, Duration::from_secs(9));
    assert_eq!(files.read_text(Path::new("/profile.fdata"))?, "half done");
    Ok(())
}

#[test]
fn an_already_finished_writer_needs_only_one_poll() -> Result<()> {
    let mut looks = 0;
    wait_for_writer_with(
        &fixture(),
        &mut Clock::new(),
        Path::new("/profile.fdata"),
        Duration::ZERO,
        Duration::ZERO,
        || {
            looks += 1;
            Ok(false)
        },
    )?;
    assert_eq!(looks, 1);
    Ok(())
}

#[test]
fn a_writer_that_never_ends_is_reported_with_its_time_and_profile() -> Result<()> {
    let mut files = fixture();
    let profile = Path::new("/profile.fdata");
    let failure = |files: &dyn FileSystem| {
        wait_for_writer_with(
            files,
            &mut Clock::new(),
            profile,
            Duration::from_secs(2),
            Duration::from_secs(10),
            || Ok(true),
        )
        .map_err(|error| error.to_string())
    };
    assert_eq!(
        failure(&files).unwrap_err(),
        "the BOLT profile writer still runs after 2 s and has written no profile"
    );
    files.put_file(profile, "12345");
    assert!(
        failure(&files)
            .unwrap_err()
            .ends_with("2 s and has written a profile of 5 bytes")
    );
    assert!(
        wait_for_writer_with(
            &files,
            &mut Clock::new(),
            profile,
            TIMEOUT,
            Duration::ZERO,
            || bail!("pgrep failed")
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn only_exit_status_1_of_pgrep_means_that_nothing_runs() -> Result<()> {
    let binary = Path::new(r"/a+b [x]/vlied");
    let callers = BTreeSet::from(["7".to_owned()]);
    for (response, expected) in [
        (output(0, "7\n8\n", ""), Some(true)),
        (output(0, "7\n", ""), Some(false)),
        (output(1, "", ""), Some(false)),
        (output(2, "", "regex error"), None),
        (output(3, "", ""), None),
        (Err(anyhow::anyhow!("no pgrep")), None),
    ] {
        let mut io = ScriptedCommands::new([response]);
        let found = runs_with(&mut io, Path::new("pgrep"), binary, &callers);
        assert_eq!(found.ok(), expected);
        assert_eq!(io.calls()[0].args, ["-f", r"/a\+b \[x]/vlied"]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        let mut killed = output(0, "", "").unwrap();
        killed.status = std::process::ExitStatus::from_raw(9);
        let mut io = ScriptedCommands::new([Ok(killed)]);
        assert!(runs_with(&mut io, Path::new("pgrep"), binary, &callers).is_err());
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
    let expected = trainer
        .profiles()
        .context("profiles resolved")?
        .join("cli/vlie-%m.profraw");
    let expected = format!("PROF={}", expected.display());
    assert!(recorded.lines().any(|line| line == expected));
    Ok(())
}

#[test]
fn trainer_command_detects_usage_outside_log_tail() -> Result<()> {
    let files = fixture();
    let trainer = trainer(
        &files,
        &RunArgs {
            binary: "/vlied".into(),
            ..RunArgs::default()
        },
    )?;
    for (code, log, expected) in [
        (0, format!("usage: vlie check\n{}", "x".repeat(5000)), false),
        (0, "normal".to_owned(), true),
        (1, "diagnostic".to_owned(), true),
        (2, "wrong".to_owned(), false),
    ] {
        let result = trainer.command_with(
            &[("VLIE_NO_DAEMON", "1".into())],
            ["check"],
            &[0, 1],
            |command| {
                assert_eq!(command.get_program(), "/vlied");
                assert_eq!(
                    command.get_args().collect::<Vec<_>>(),
                    ["--oneshot", "check"]
                );
                assert_eq!(
                    command.get_envs().collect::<Vec<_>>(),
                    [(
                        std::ffi::OsStr::new("VLIE_NO_DAEMON"),
                        Some(std::ffi::OsStr::new("1"))
                    )]
                );
                Ok((
                    vlie_test_mocks::xtask_external::exit_status(code),
                    log.into_bytes(),
                ))
            },
        );
        assert_eq!(result.is_ok(), expected);
        if let Err(TrainError::Failure(error)) = result {
            assert!(error.to_string().contains(&format!("check exited {code}")));
        }
    }
    assert!(
        trainer
            .command_with(&[], ["check"], &[0], |_| bail!("spawn failed"))
            .is_err()
    );
    Ok(())
}

#[test]
fn trainer_retries_and_exhausts_unusable_static_bolt_profiles() -> Result<()> {
    let mut files = fixture();
    let trainer = trainer(&files, &static_args())?;
    let root = Path::new("/corpus/demo");
    let profile = Path::new("/profile.fdata");
    // The first attempt's cold profile succeeds, but its warm profile fails.
    // The next two attempts must not keep that first profile.
    let mut commands = ScriptedCommands::new([1, 0, 1, 0, 0].map(|code| output(code, "", "")));
    trainer.scenario_with(&mut files, root, Scenario::Cli, |files| {
        for _ in 0..2 {
            files.write(profile, b"raw profile")?;
            trainer.collect_with(files, &mut commands, |_| Ok(Duration::ZERO))?;
        }
        Ok(())
    })?;
    assert_eq!(commands.calls().len(), 5);
    assert_eq!(
        files.read_text(Path::new("/profile.fdata.1"))?,
        "raw profile"
    );
    assert_eq!(
        files.read_text(Path::new("/profile.fdata.2"))?,
        "raw profile"
    );
    assert!(files.file_len(Path::new("/profile.fdata.3")).is_none());
    let mut commands = ScriptedCommands::new([1, 1, 1].map(|code| output(code, "", "")));
    let err = trainer
        .scenario_with(&mut files, root, Scenario::Cli, |files| {
            files.write(profile, b"raw profile")?;
            trainer.collect_with(files, &mut commands, |_| Ok(Duration::ZERO))
        })
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("demo, cli: BOLT wrote no usable profile")
    );
    assert!(files.file_len(profile).is_none());
    assert_eq!(commands.calls().len(), 3);
    Ok(())
}

#[test]
fn collection_refuses_missing_empty_invalid_and_unwritable_profiles() -> Result<()> {
    let mut files = fixture();
    let trainer = trainer(&files, &static_args())?;
    let mut commands = ScriptedCommands::new([]);
    let profile = Path::new("/profile.fdata");
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| Ok(Duration::ZERO)),
        Err(TrainError::UnusableProfile)
    ));
    files.put_file(profile, "");
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| Ok(Duration::ZERO)),
        Err(TrainError::UnusableProfile)
    ));
    assert!(files.file_len(profile).is_none());
    files.put_directory(profile);
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| Ok(Duration::ZERO)),
        Err(TrainError::Failure(_))
    ));
    files.put_file(profile, "raw");
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| bail!("wait failed")),
        Err(TrainError::Failure(_))
    ));
    let mut commands = ScriptedCommands::new([Err(anyhow::anyhow!("no merge-fdata"))]);
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| Ok(Duration::ZERO)),
        Err(TrainError::Failure(_))
    ));
    let mut commands = ScriptedCommands::new([output(0, "", "")]);
    files.set_failure(
        vlie_test_mocks::xtask_effects::FileOperation::Rename,
        "/profile.fdata.1",
        std::io::ErrorKind::PermissionDenied,
    );
    assert!(matches!(
        trainer.collect_with(&mut files, &mut commands, |_| Ok(Duration::ZERO)),
        Err(TrainError::Failure(_))
    ));
    assert_eq!(files.read_text(profile)?, "raw");
    Ok(())
}

/// A server that refuses anything but a rename trains nothing, for instance
/// one that isn't indexed yet.
#[test]
fn only_a_rename_may_be_refused() -> Result<()> {
    use serde_json::json;
    use vlie_xtask_release::release::pgo_train::scenarios::ask;
    for (method, accepted) in [
        ("textDocument/prepareRename", true),
        ("textDocument/rename", true),
        ("textDocument/references", false),
        ("textDocument/hover", false),
        ("shutdown", false),
    ] {
        let mut server = Session::new([json!({"error":{"code":-32803,"message":"no"}})]);
        let answer = ask(&mut server, method, &json!({}));
        assert_eq!(answer.is_ok(), accepted, "{method}: {answer:?}");
    }
    for reply in [
        json!({"result":null,"error":{"code":-32803}}),
        json!({}),
        json!({"error":{"code":-32800}}),
    ] {
        assert!(
            ask(
                &mut Session::new([reply]),
                "textDocument/rename",
                &json!({})
            )
            .is_err()
        );
    }
    assert!(
        ask(
            &mut Session::new([json!({"result":null})]),
            "shutdown",
            &json!({})
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn training_filters_intersect_without_reordering_the_projects() {
    let everything = selected(&FilterArgs::default()).unwrap();
    assert_eq!(everything.len(), 30);
    let java = selected(&FilterArgs {
        language: Some(Language::Java),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(java, everything[..10]);
    let kotlin = selected(&FilterArgs {
        language: Some(Language::Kotlin),
        half: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        kotlin,
        everything[10..20]
            .iter()
            .step_by(2)
            .copied()
            .collect::<Vec<_>>()
    );
    let bolt = selected(&FilterArgs {
        bolt: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(bolt.len(), 9);
    assert_eq!(bolt[..3], ["jsoup", "vavr", "jackson-databind"]);
    assert_eq!(
        selected(&FilterArgs {
            bolt: true,
            language: Some(Language::Kotlin),
            ..Default::default()
        })
        .unwrap(),
        ["hoplite", "ktlint", "kotlin-result"]
    );
    assert_eq!(
        selected(&FilterArgs {
            project: Some("moshi".to_owned()),
            ..Default::default()
        })
        .unwrap(),
        ["moshi"]
    );
    assert!(
        selected(&FilterArgs {
            project: Some("moshi".to_owned()),
            language: Some(Language::Java),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        selected(&FilterArgs {
            project: Some("hikaricp".to_owned()),
            bolt: true,
            ..Default::default()
        })
        .is_err()
    );
}

use serde_json::{Value, json};
use vlie_xtask_release::release::pgo_train::{
    scenarios::{CliWorkload, TrainingSession, cli_session, lsp_session, mcp_session},
    sources::Source,
};

struct Session {
    requests: vlie_test_mocks::xtask_external::ScriptedCalls<(String, Value), Value>,
    notifications: Vec<(String, Value)>,
    waits: Vec<String>,
}

impl Session {
    fn new(replies: impl IntoIterator<Item = Value>) -> Self {
        Self {
            requests: vlie_test_mocks::xtask_external::ScriptedCalls::new(replies),
            notifications: Vec::new(),
            waits: Vec::new(),
        }
    }
}

impl TrainingSession for Session {
    fn request(&mut self, method: &str, params: &Value) -> Result<Value> {
        Ok(self
            .requests
            .call((method.to_owned(), params.clone()))
            .unwrap_or_else(|| json!({"result":{}})))
    }
    fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.notifications.push((method.to_owned(), params));
        Ok(())
    }
    fn wait_for(&mut self, prefix: &str) -> Result<()> {
        self.waits.push(prefix.to_owned());
        Ok(())
    }
}

fn sources(root: &Path) -> Vec<Source> {
    vec![
        Source::new(root, "A.java".into(), "alpha();".into()),
        Source::new(root, "B.kt".into(), "beta();".into()),
    ]
}

#[test]
fn cli_training_uses_one_file_of_each_language_and_bolt_uses_a_single_check() {
    let root = Path::new("/project");
    let scratch = Path::new("/scratch");
    let mut files = fixture();
    files.put_directory(scratch);
    let sources = sources(root);
    let mut calls = Vec::new();
    assert!(
        cli_session(
            &mut files,
            root,
            &sources,
            CliWorkload::Full,
            scratch,
            |args, statuses| {
                calls.push((
                    args.iter()
                        .map(|arg| arg.to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    statuses.to_vec(),
                ));
                Ok(())
            }
        )
        .is_ok()
    );
    assert_eq!(calls.len(), 15);
    assert_eq!(
        calls[0].0,
        ["check", "--all", "--project", "/project", "--no-sync"]
    );
    assert!(
        calls[1]
            .0
            .contains(&"/project/B.kt=/scratch/edited.kt".to_owned())
    );
    assert!(
        calls[2]
            .0
            .contains(&"/project/A.java=/scratch/edited.java".to_owned())
    );
    assert_eq!(
        files.read_text(&scratch.join("edited.kt")).unwrap(),
        "beta();\n// An edit.\n"
    );
    assert_eq!(
        files.read_text(&scratch.join("edited.java")).unwrap(),
        "alpha();\n// An edit.\n"
    );
    for (args, statuses) in &calls[3..] {
        assert_eq!(
            statuses,
            if ["fmt", "outline"].contains(&args[0].as_str()) {
                &[0, 1][..]
            } else {
                &[0, 1, 2, 3][..]
            }
        );
    }
    let mut calls = 0;
    assert!(
        cli_session(
            &mut files,
            root,
            &sources,
            CliWorkload::CheckOnly,
            scratch,
            |_, _| {
                calls += 1;
                Ok(())
            }
        )
        .is_ok()
    );
    assert_eq!(calls, 1);
    assert!(
        cli_session(
            &mut files,
            root,
            &sources,
            CliWorkload::Full,
            scratch,
            |_, _| Err(TrainError::Failure(anyhow::anyhow!("failed")))
        )
        .is_err()
    );
}

#[test]
fn editor_training_initializes_indexes_reads_edits_and_shuts_down() {
    let root = if cfg!(windows) {
        Path::new("C:\\project")
    } else {
        Path::new("/project")
    };
    let mut server = Session::new([]);
    let sources = sources(root);
    lsp_session(&mut server, root, &sources).unwrap();
    let requests = server.requests.calls();
    assert_eq!(requests.first().unwrap().0, "initialize");
    assert_eq!(server.waits, ["indexed"]);
    assert_eq!(requests.last().unwrap().0, "shutdown");
    assert_eq!(server.notifications.first().unwrap().0, "initialized");
    assert_eq!(server.notifications.last().unwrap().0, "exit");
    assert_eq!(
        server
            .notifications
            .iter()
            .filter(|(method, _)| method == "textDocument/didOpen")
            .count(),
        2
    );
    assert_eq!(
        server
            .notifications
            .iter()
            .filter(|(method, _)| method == "textDocument/didClose")
            .count(),
        2
    );
    for name in [
        "documentSymbol",
        "foldingRange",
        "semanticTokens/full",
        "codeLens",
        "inlayHint",
        "formatting",
        "hover",
        "definition",
        "typeDefinition",
        "implementation",
        "documentHighlight",
        "signatureHelp",
        "prepareRename",
        "references",
        "codeAction",
        "rename",
        "completion",
        "diagnostic",
    ] {
        assert!(
            requests
                .iter()
                .any(|(method, _)| method == &format!("textDocument/{name}")),
            "{name}"
        );
    }
    assert_eq!(
        requests
            .iter()
            .filter(|(method, _)| method == "textDocument/completion")
            .count(),
        8
    );
    let hints = requests
        .iter()
        .find(|(method, _)| method == "textDocument/inlayHint")
        .unwrap();
    assert_eq!(hints.1["range"]["end"], json!({"line":0,"character":8}));
    for replies in [
        vec![json!({"error":{"code":0}})],
        vec![json!({"result":{}}), json!({"error":{"code":0}})],
    ] {
        assert!(lsp_session(&mut Session::new(replies), root, &sources).is_err());
    }
}

#[test]
fn agent_training_runs_read_scripts_and_only_java_signature_in_dry_run_mode() {
    let root = Path::new("/project");
    let scripts = Path::new("/scripts");
    let mut files = fixture();
    for script in [
        "overview",
        "relations",
        "diagnostics",
        "rename",
        "signature",
    ] {
        files.put_file(scripts.join(format!("{script}.star")), script);
    }
    let sources = sources(root);
    let mut server = Session::new([]);
    mcp_session(&mut server, &files, scripts, root, &sources).unwrap();
    let calls = server.requests.calls();
    assert_eq!(calls.len(), 8);
    assert_eq!(calls[0].1["arguments"]["script"], "overview");
    let dry: Vec<_> = calls
        .iter()
        .filter(|(_, params)| params["arguments"]["mode"] == "dry_run")
        .collect();
    assert_eq!(dry.len(), 3);
    assert!(
        dry.iter()
            .all(|(_, params)| params["arguments"]["allow_dirty"] == true)
    );
    assert!(
        calls.iter().all(
            |(method, params)| method == "tools/call" && params["arguments"]["no_sync"] == true
        )
    );
    assert!(dry.iter().any(
        |(_, params)| params["arguments"]["script"].as_str().unwrap()
            == "path = \"A.java\"\nindex = 0\nsignature"
    ));
    // A dry-run failure is work, but a malformed reply and any required-script failure abort training.
    let ok = json!({"result":{}});
    let mut server = Session::new([
        ok.clone(),
        ok.clone(),
        ok,
        json!({"result":{"isError":true}}),
    ]);
    mcp_session(&mut server, &files, scripts, root, &sources).unwrap();
    for failure in [
        json!({"result":{"isError":true}}),
        json!({"result":{"isError":"true"}}),
        json!({"error":{"code":1}}),
        json!({"result": null}),
    ] {
        assert!(
            mcp_session(
                &mut Session::new([failure]),
                &files,
                scripts,
                root,
                &sources
            )
            .is_err()
        );
    }
    files.remove_file(&scripts.join("overview.star")).unwrap();
    assert!(mcp_session(&mut Session::new([]), &files, scripts, root, &sources).is_err());
}

#[test]
fn project_training_removes_its_configuration_on_success_and_failure_and_keeps_user_config() {
    let mut files = fixture();
    let trainer = trainer(
        &files,
        &RunArgs {
            binary: "/vlied".into(),
            ..RunArgs::default()
        },
    )
    .unwrap();
    assert!(
        trainer
            .project_with(
                &mut files,
                "demo",
                |_| panic!("absent"),
                |_, _, _| panic!("absent")
            )
            .is_err()
    );
    files.put_directory("/corpus/demo");
    let config = Path::new("/corpus/demo/.vlie.toml");
    for failed in [false, true] {
        let mut runs = Vec::new();
        let result = trainer.project_with(
            &mut files,
            "demo",
            |root| Ok(sources(root)),
            |_, sources, scenario| {
                assert_eq!(sources.len(), 2);
                runs.push(scenario.to_string());
                if failed && runs.len() == 2 {
                    bail!("failed");
                }
                Ok(())
            },
        );
        assert_eq!(result.is_err(), failed);
        assert_eq!(
            runs,
            if failed {
                vec!["cli", "lsp"]
            } else {
                vec!["cli", "lsp", "mcp"]
            }
        );
        assert!(files.file_len(config).is_none());
    }
    files.put_file(config, "user config");
    trainer
        .project_with(
            &mut files,
            "demo",
            |root| Ok(sources(root)),
            |_, _, _| Ok(()),
        )
        .unwrap();
    assert_eq!(files.read_text(config).unwrap(), "user config");
    let mut starts = Vec::new();
    assert!(
        trainer
            .starts_with(
                Path::new("/corpus/demo"),
                Scenario::Cli,
                Path::new("/cache"),
                |cache| {
                    starts.push(cache.to_owned());
                    Ok(())
                }
            )
            .is_ok()
    );
    assert_eq!(starts, [Path::new("/cache"); 2]);
}
