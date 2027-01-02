// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
#[test]
fn acceptance_workspace_is_private_and_cleaned_up() {
    use std::{fs, os::unix::fs::PermissionsExt};
    use vlie_xtask_release::release::acceptance::ScenarioWorkspace;

    let workspace = ScenarioWorkspace::create().unwrap();
    let scratch = workspace.scratch().to_owned();
    let daemon = workspace.daemon().to_owned();
    assert!(daemon.starts_with(&scratch));
    for private in [&scratch, &daemon] {
        assert_eq!(
            fs::metadata(private).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    drop(workspace);
    assert!(!scratch.exists());
    assert!(!daemon.exists());
}

mod contracts {
    use std::{collections::BTreeMap, ffi::OsString, path::Path, time::Duration};

    use anyhow::Result;
    use serde_json::{Value, json};
    use vlie_test_mocks::xtask_external::{MemoryTree, ScriptedCalls};
    use vlie_xtask_release::release::acceptance::{
        CandidateProject, McpConnection, check_mcp_with, check_project_with,
    };

    use crate::ports::{ScriptedCommands, output};

    fn diagnostic() -> Value {
        json!({
            "code":"J08001","severity":"error",
            "file":"src/main/java/example/App.java",
            "range":{"start":{"line":9}},
        })
    }

    #[test]
    fn cli_requires_trust_sync_model_and_exact_diagnostic() {
        let base = diagnostic();
        let mut wrong_code = base.clone();
        wrong_code["code"] = json!("J33009");
        let mut wrong_line = base.clone();
        wrong_line["range"] = json!({"start":{"line":8}});
        let mut wrong_file = base.clone();
        wrong_file["file"] = json!("other/App.java");
        let mut warning = base.clone();
        warning["severity"] = json!("warning");
        let cases = [
            ("success", vec![base.clone()], true),
            (
                "extra",
                vec![base.clone(), json!({"code":"J33062","severity":"warning"})],
                false,
            ),
            ("wrong_code", vec![wrong_code], false),
            ("wrong_line", vec![wrong_line], false),
            ("wrong_file", vec![wrong_file], false),
            ("warning", vec![warning], false),
            ("wrong_status", vec![base.clone()], false),
            ("missing_model", vec![base.clone()], false),
            ("failed_sync", vec![base.clone()], false),
            ("failed_trust", vec![base], false),
        ];
        let project = Path::new("project with spaces");
        let binary = Path::new("vlie");
        let environment = BTreeMap::from([("HOME".to_owned(), OsString::from("isolated"))]);
        let candidate = || CandidateProject {
            binary,
            project,
            environment: &environment,
        };
        for (name, diagnostics, succeeds) in cases {
            let payload = diagnostics
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            let trust = if name == "failed_trust" { 2 } else { 0 };
            let sync = if name == "failed_sync" { 2 } else { 0 };
            let check = if name == "wrong_status" { 0 } else { 1 };
            let mut runner = ScriptedCommands::new([
                output(trust, "", ""),
                output(sync, "", ""),
                output(check, payload, ""),
            ]);
            let mut tree = MemoryTree::default();
            if name != "missing_model" {
                tree.write(&project.join(".vlie/project.json"), "{}");
            }
            let result = check_project_with(&candidate(), &mut runner, |path| tree.is_file(path));
            assert_eq!(result.is_ok(), succeeds, "{name}: {result:?}");
            let count = match name {
                "failed_trust" => 1,
                "failed_sync" | "missing_model" => 2,
                _ => 3,
            };
            assert_eq!(runner.calls().len(), count);
            for (index, call) in runner.calls().iter().enumerate() {
                let args: &[&str] = match index {
                    0 => &["trust", "--grant"],
                    1 => &["sync", "--capture", "off", "--project-dir"],
                    _ => &["check", "--no-sync", "--format", "json"],
                };
                let expected: Vec<_> = args
                    .iter()
                    .copied()
                    .map(OsString::from)
                    .chain([project.as_os_str().to_owned()])
                    .collect();
                assert_eq!(call.args, expected);
                assert_eq!(call.program, binary.as_os_str());
                assert_eq!(call.directory.as_deref(), Some(project));
                assert_eq!(
                    call.environment[&OsString::from("HOME")],
                    Some(OsString::from("isolated"))
                );
                assert_eq!(call.capture, index == 2);
                assert_eq!(
                    call.timeout,
                    Some(Duration::from_secs(if index == 2 { 180 } else { 300 }))
                );
            }
        }
        for response in [
            output(1, [0xff], ""),
            output(1, "not JSON", ""),
            Err(anyhow::anyhow!("could not run check")),
        ] {
            let mut runner =
                ScriptedCommands::new([output(0, "", ""), output(0, "", ""), response]);
            assert!(check_project_with(&candidate(), &mut runner, |_| true).is_err());
        }
    }

    struct Mcp {
        replies: ScriptedCalls<i64, Result<String>>,
        sent: Vec<Value>,
        finished: bool,
        finish_error: bool,
    }

    impl Mcp {
        fn new(replies: impl IntoIterator<Item = Result<String>>) -> Self {
            Self {
                replies: ScriptedCalls::new(replies),
                sent: Vec::new(),
                finished: false,
                finish_error: false,
            }
        }
    }

    impl McpConnection for Mcp {
        fn send(&mut self, frame: &str) -> Result<()> {
            self.sent.push(serde_json::from_str(frame)?);
            Ok(())
        }

        fn receive(&mut self, id: i64) -> Result<String> {
            self.replies.call(id).unwrap()
        }

        fn finish(&mut self) -> Result<()> {
            self.finished = true;
            anyhow::ensure!(!self.finish_error, "unexpected MCP output");
            Ok(())
        }
    }

    fn discover() -> Value {
        json!({"jsonrpc":"2.0","id":1,"result":{}})
    }

    fn tools() -> Value {
        json!({"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"vlie_eval"}]}})
    }

    fn answer(callers: &str) -> Value {
        json!({"jsonrpc":"2.0","id":3,"result":{"isError":false,"content":[{"text":callers}]}})
    }

    #[test]
    fn mcp_failure_and_wrong_callers_fail_the_scenario() {
        let mut closed = Mcp::new([Err(anyhow::anyhow!("closed without replying"))]);
        assert!(check_mcp_with(&mut closed).is_err());
        assert_eq!(closed.sent.len(), 1);
        assert!(!closed.finished);

        for (callers, succeeds) in [(r#"["example.App#caller"]"#, true), ("[]", false)] {
            let notification = json!({"jsonrpc":"2.0","method":"notifications/message"});
            let mut mcp = Mcp::new(
                [discover(), notification, tools(), answer(callers)]
                    .map(|value| Ok(value.to_string())),
            );
            assert_eq!(check_mcp_with(&mut mcp).is_ok(), succeeds);
            assert!(mcp.finished);
            assert_eq!(mcp.replies.calls(), &[1, 2, 2, 3]);
            assert_eq!(mcp.sent[0]["method"], "server/discover");
            assert_eq!(mcp.sent[1]["method"], "tools/list");
            assert_eq!(mcp.sent[2]["method"], "tools/call");
            assert_eq!(mcp.sent[2]["params"]["name"], "vlie_eval");
            assert_eq!(mcp.sent[2]["params"]["arguments"]["no_sync"], true);
            assert!(
                mcp.sent[2]["params"]["arguments"]["script"]
                    .as_str()
                    .unwrap()
                    .contains("callers()")
            );
            for (index, request) in mcp.sent.iter().enumerate() {
                assert_eq!(request["id"], index + 1);
                assert_eq!(request["jsonrpc"], "2.0");
                assert_eq!(
                    request["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
                    "2026-07-28"
                );
            }
        }
        let mut bad_tools = tools();
        bad_tools["result"]["tools"] = json!([{"name":"vlie_eval"},{"x":1}]);
        let mut mcp = Mcp::new(
            [discover(), bad_tools, answer(r#"["example.App#caller"]"#)]
                .map(|value| Ok(value.to_string())),
        );
        assert!(check_mcp_with(&mut mcp).is_err());
    }

    #[test]
    fn mcp_rejects_malformed_frames_wrong_ids_and_nonexclusive_results() {
        for malformed in [
            "not JSON".to_owned(),
            json!({"jsonrpc":"1.0","id":1,"result":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":2,"result":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":1,"error":{"code":-1}}).to_string(),
            json!({"jsonrpc":"2.0","id":1,"result":{},"error":{"code":-1}}).to_string(),
        ] {
            let mut mcp = Mcp::new([Ok(malformed)]);
            assert!(check_mcp_with(&mut mcp).is_err());
            assert_eq!(mcp.sent.len(), 1);
            assert!(!mcp.finished);
        }
        let mut mcp = Mcp::new(
            [discover(), tools(), answer(r#"["example.App#caller"]"#)]
                .map(|value| Ok(value.to_string())),
        );
        mcp.finish_error = true;
        assert!(
            check_mcp_with(&mut mcp)
                .unwrap_err()
                .to_string()
                .contains("unexpected MCP output")
        );
    }

    #[test]
    fn mcp_acceptance_requires_a_single_named_tool_and_successful_caller_text() {
        for bad_tools in [
            json!({}),
            json!({"tools":null}),
            json!({"tools":[]}),
            json!({"tools":[{"name":"wrong"}]}),
            json!({"tools":[{"name":"vlie_eval"},{"name":"vlie_eval"}]}),
        ] {
            let reply = json!({"jsonrpc":"2.0","id":2,"result":bad_tools});
            let mut mcp = Mcp::new(
                [discover(), reply, answer(r#"["example.App#caller"]"#)]
                    .map(|value| Ok(value.to_string())),
            );
            assert!(check_mcp_with(&mut mcp).is_err());
        }
        for result in [
            json!({"isError":true}),
            json!({"isError":false,"content":[]}),
            json!({"isError":false,"content":[{"text":"invalid JSON"}]}),
            json!({"isError":false,"content":[{"text":r#"["example.App#other"]"#}]}),
        ] {
            let reply = json!({"jsonrpc":"2.0","id":3,"result":result});
            let mut mcp = Mcp::new([discover(), tools(), reply].map(|value| Ok(value.to_string())));
            assert!(check_mcp_with(&mut mcp).is_err());
        }
    }
}

mod scenario {
    use crate::ports::{ScriptedCommands, output};
    use anyhow::Result;
    use std::{
        collections::BTreeMap,
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
        process::{Command, ExitStatus, Output},
        time::Duration,
    };
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_release::release::{
        acceptance::{CandidateProject, Scenario, ScenarioIo, run_scenario_with},
        commands::Commands,
    };

    #[derive(Debug, PartialEq, Eq)]
    enum ProjectWork {
        Copy(PathBuf, PathBuf),
        Cli(PathBuf, PathBuf, BTreeMap<String, OsString>),
        Mcp(PathBuf, PathBuf, BTreeMap<String, OsString>),
    }

    struct ScenarioMock {
        commands: ScriptedCommands,
        work: ScriptedCalls<ProjectWork, Result<()>>,
        fallback: bool,
    }

    impl Commands for ScenarioMock {
        fn status(
            &mut self,
            command: &mut Command,
            timeout: Option<Duration>,
        ) -> Result<ExitStatus> {
            self.commands.status(command, timeout)
        }
        fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
            self.commands.output(command, timeout)
        }
    }

    impl ScenarioIo for ScenarioMock {
        fn copy_project(&mut self, from: &Path, to: &Path) -> Result<()> {
            self.work
                .call(ProjectWork::Copy(from.to_owned(), to.to_owned()))
                .unwrap()
        }
        fn check_project(&mut self, candidate: CandidateProject<'_>) -> Result<()> {
            self.work
                .call(ProjectWork::Cli(
                    candidate.binary.to_owned(),
                    candidate.project.to_owned(),
                    candidate.environment.clone(),
                ))
                .unwrap()
        }
        fn check_mcp(&mut self, candidate: CandidateProject<'_>) -> Result<()> {
            self.work
                .call(ProjectWork::Mcp(
                    candidate.binary.to_owned(),
                    candidate.project.to_owned(),
                    candidate.environment.clone(),
                ))
                .unwrap()
        }
        fn fallback_vlie(&self, _: &Path, _: &OsStr) -> bool {
            self.fallback
        }
    }

    fn config(architecture: &str) -> Scenario<'_> {
        Scenario {
            assets: Path::new("assets"),
            version: "1.2.3",
            root: Path::new("repo"),
            xtask: Path::new("prebuilt/xtask"),
            original_path: OsStr::new("tools"),
            scratch: Path::new("scratch"),
            daemon: Path::new("scratch/daemon"),
            architecture,
        }
    }

    fn success() -> ScenarioMock {
        ScenarioMock {
            commands: ScriptedCommands::new([
                output(0, "", ""),
                output(0, "vlie 1.2.3\n", ""),
                output(0, "", ""),
                output(0, "", ""),
                output(0, "", ""),
            ]),
            work: ScriptedCalls::new((0..6).map(|_| Ok(()))),
            fallback: false,
        }
    }

    #[test]
    fn editor_jobs_run_the_prebuilt_xtask_in_repo_root_with_isolated_home() {
        let mut io = success();
        run_scenario_with(&config("x86_64"), &mut io).unwrap();
        let calls = io.commands.calls();
        assert_eq!(calls.len(), 5);
        let home = Path::new("scratch/home");
        let expected_candidate = home.join(".local/bin/vlie");
        assert_eq!(calls[0].program, "sh");
        assert_eq!(
            calls[0].args,
            [
                Path::new("assets/install.sh").as_os_str().to_owned(),
                "--assets".into(),
                "assets".into(),
                "--version".into(),
                "1.2.3".into(),
            ]
        );
        assert_eq!(calls[1].program, expected_candidate.as_os_str());
        assert_eq!(calls[1].args, ["version"]);
        assert_eq!(calls[2].program, Path::new("prebuilt/xtask").as_os_str());
        assert_eq!(calls[2].directory.as_deref(), Some(Path::new("repo")));
        assert_eq!(
            calls[2].args,
            ["editor-test", "prepare-e2e", "--model-project"]
                .map(OsString::from)
                .into_iter()
                .chain([Path::new("repo/tools/acceptance/maven")
                    .as_os_str()
                    .to_owned()])
                .collect::<Vec<_>>()
        );
        assert_eq!(calls[3].program, "xvfb-run");
        assert_eq!(
            calls[3].directory.as_deref(),
            Some(Path::new("repo/editors/vscode"))
        );
        assert!(
            calls[3].args.contains(
                &Path::new("assets/vlie-1.2.3-linux-x64.vsix")
                    .as_os_str()
                    .to_owned()
            )
        );
        assert_eq!(calls[4].program, Path::new("prebuilt/xtask").as_os_str());
        assert_eq!(calls[4].directory.as_deref(), Some(Path::new("repo")));
        assert_eq!(calls[4].args, ["editor-test", "neovim-e2e"]);
        let env = |index: usize, key: &str| {
            calls[index].environment[&OsString::from(key)]
                .as_deref()
                .unwrap()
        };
        for index in 0..5 {
            assert_eq!(env(index, "HOME"), home.as_os_str());
            assert_eq!(
                env(index, "VLIE_DAEMON_DIR"),
                Path::new("scratch/daemon").as_os_str()
            );
            assert_eq!(env(index, "VLIE_DAEMON_IDLE_TIMEOUT_SECS"), "0");
        }
        assert!(!env(2, "MAVEN_ARGS").to_string_lossy().ends_with(" -o"));
        assert!(env(3, "MAVEN_ARGS").to_string_lossy().ends_with(" -o"));
        assert_eq!(env(3, "PATH"), "tools");
        assert_eq!(
            std::env::split_paths(env(4, "PATH")).next().unwrap(),
            home.join(".local/bin")
        );
        let work = io.work.calls();
        for (index, name) in ["maven", "gradle"].into_iter().enumerate() {
            let from = Path::new("repo/tools/acceptance").join(name);
            let to = Path::new("scratch").join(name);
            assert_eq!(work[index * 3], ProjectWork::Copy(from, to.clone()));
            for job in &work[index * 3 + 1..index * 3 + 3] {
                match job {
                    ProjectWork::Cli(binary, project, environment)
                    | ProjectWork::Mcp(binary, project, environment) => {
                        assert_eq!(binary, &expected_candidate);
                        assert_eq!(project, &to);
                        assert!(environment["MAVEN_ARGS"].to_string_lossy().ends_with(" -o"));
                    }
                    ProjectWork::Copy(..) => panic!("expected project check"),
                }
            }
        }
        let mut arm = success();
        run_scenario_with(&config("aarch64"), &mut arm).unwrap();
        assert!(
            arm.commands.calls()[3].args.contains(
                &Path::new("assets/vlie-1.2.3-linux-arm64.vsix")
                    .as_os_str()
                    .to_owned()
            )
        );
    }

    #[test]
    fn acceptance_rejects_bad_install_version_warmup_and_editor_results() {
        for failure in 0..5 {
            let mut io = success();
            io.commands = ScriptedCommands::new((0..5).map(|index| {
                output(
                    if index == failure { 1 } else { 0 },
                    if index == 1 { "vlie 1.2.3" } else { "" },
                    "",
                )
            }));
            assert!(run_scenario_with(&config("x86_64"), &mut io).is_err());
            assert_eq!(io.commands.calls().len(), failure + 1);
        }
        let mut wrong = success();
        wrong.commands = ScriptedCommands::new([output(0, "", ""), output(0, "vlie 1.2.4", "")]);
        assert!(run_scenario_with(&config("x86_64"), &mut wrong).is_err());
        assert!(wrong.work.calls().is_empty());
    }

    #[test]
    fn acceptance_stops_for_failed_project_operations_or_an_unisolated_path() {
        for failed in 0..6 {
            let mut io = success();
            io.work = ScriptedCalls::new((0..6).map(|i| {
                if i == failed {
                    Err(anyhow::anyhow!("project operation failed"))
                } else {
                    Ok(())
                }
            }));
            assert_eq!(
                run_scenario_with(&config("x86_64"), &mut io)
                    .unwrap_err()
                    .to_string(),
                "project operation failed"
            );
            assert_eq!(io.work.calls().len(), failed + 1);
            assert_eq!(io.commands.calls().len(), 3);
        }
        let mut io = success();
        io.fallback = true;
        assert!(
            run_scenario_with(&config("x86_64"), &mut io)
                .unwrap_err()
                .to_string()
                .contains("isolated PATH")
        );
        assert_eq!(io.commands.calls().len(), 3);
        let mut io = success();
        assert!(run_scenario_with(&config("riscv64"), &mut io).is_err());
        assert!(io.commands.calls().is_empty());
    }
}
