// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Verified guide parsing, shell-block execution decisions, and
//! support-page consistency.

use vlie_test_support as _;

mod verified {
    use anyhow::{Context, Result};

    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_guide::guide::{
        Block, GuideHost, GuideRun, Step, checked_binary, run_guide, run_page, runnable,
        verified_blocks,
    };

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    fn block(exit: i32, command: &str, output: &[&str]) -> Block {
        Block {
            line: 1,
            exit,
            needs: Vec::new(),
            commands: vec![Step {
                command: command.to_owned(),
                output: lines(output),
            }],
        }
    }

    #[test]
    fn reads_the_commands_and_marked_output_of_verified_blocks_only() -> Result<()> {
        let page = "# Page\n\n```sh\nrm -rf /\n```\n\n\
                    ```console verified exit=1\n$ echo a \\\n  b\n$ vlie check\nfinding\n```\n";
        assert_eq!(
            verified_blocks(page)?,
            [Block {
                line: 7,
                exit: 1,
                needs: Vec::new(),
                commands: vec![
                    Step {
                        command: "echo a \\\n  b".to_owned(),
                        output: Vec::new(),
                    },
                    Step {
                        command: "vlie check".to_owned(),
                        output: lines(&["finding"]),
                    },
                ],
            }]
        );
        Ok(())
    }

    #[test]
    fn rejects_a_block_that_would_silently_not_run_as_written() {
        for page in [
            "```sh verified\n$ true\n```\n",
            "```console verifed exit=1\n$ true\n```\n",
            "```console verifed\n$ true\n```\n",
            "```sh verifed\n$ true\n```\n",
            "```console verified exit=one\n$ true\n```\n",
            "```console verified quiet\n$ true\n```\n",
            "```console needs=nvim\n$ true\n```\n",
            "```console verified needs=\n$ true\n```\n",
            "```console verified verified\n$ true\n```\n",
            "```console verified exit=1 exit=2\n$ true\n```\n",
            concat!("```console verified\n$ echo ", "\\", "\n```\n"),
            "```console verified\noutput\n```\n",
            "```console verified\n```\n",
        ] {
            assert!(verified_blocks(page).is_err(), "{page}");
        }
    }

    #[test]
    fn a_verified_fence_accepts_multiple_required_programs_and_non_shell_fences() -> Result<()> {
        let markdown = "```rust,ignore\nfn example() {}\n```\n\n```console,verified,needs=one needs=two\n$ go\n```\n";
        let blocks = verified_blocks(markdown)?;
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].needs, ["one", "two"]);
        assert_eq!(blocks[0].exit, 0);
        assert_eq!(blocks[0].line, 5);
        Ok(())
    }

    #[test]
    fn trailing_marked_blank_lines_are_ignored_but_interior_lines_are_significant() -> Result<()> {
        let step = Step {
            command: "print".to_owned(),
            output: lines(&["first", "", "second", "", " "]),
        };
        assert!(step.matches_output("first\n\nsecond\n\n")?);
        assert!(step.matches_output("first\n\nsecond  ")?);
        assert!(!step.matches_output("first\nsecond\n")?);
        let blank = Step {
            command: "true".to_owned(),
            output: lines(&[" ", ""]),
        };
        assert!(blank.matches_output("\n ")?);
        assert!(!blank.matches_output("unexpected")?);
        Ok(())
    }

    #[test]
    fn empty_marked_commands_cannot_silently_succeed() {
        for page in [
            "```console verified\n$ \n```\n",
            "```console verified\n$    \n```\n",
        ] {
            assert!(verified_blocks(page).is_err(), "{page:?}");
        }
    }

    #[test]
    fn matching_output_escapes_regex_literals_and_handles_crlf() -> Result<()> {
        let literal = Step {
            command: "run".to_owned(),
            output: lines(&["[x].*? (a) +", "end..."]),
        };
        assert!(literal.matches_output("[x].*? (a) +   \r\nend details\r\n")?);
        assert!(!literal.matches_output("[x].*? (a) +\nend\nextra\n")?);
        assert!(!literal.matches_output("x\nend\n")?);
        Ok(())
    }

    #[test]
    fn matches_marked_output_in_full_with_elisions() -> Result<()> {
        let step = Step {
            command: "vlie".to_owned(),
            output: lines(&["vlie ...", "...", "done (1)"]),
        };
        assert!(step.matches_output("vlie 1.2.3\ndone (1)\n")?);
        assert!(step.matches_output("vlie 1.2.3\na\nb\ndone (1)\n")?);
        assert!(!step.matches_output("vlie 1.2.3\ndone (1)\nmore\n")?);
        assert!(!step.matches_output("other\nvlie 1.2.3\ndone (1)\n")?);
        assert!(!step.matches_output("vlie 1.2.3\ndone 1\n")?);
        Ok(())
    }

    #[test]
    fn fails_on_a_changed_exit_status_or_marked_output() -> Result<()> {
        let run = |block: Block, status, output: &str| {
            let mut runner = ScriptedCalls::new([(Some(status), output.to_owned())]);
            run_page(&[block], |command| {
                runner
                    .call(command.to_owned())
                    .context("unexpected command")
            })
        };
        run(block(3, "command", &["out", "err"]), 3, "out\nerr\n")?;
        let status = run(block(0, "command", &[]), 3, "").map_err(|error| error.to_string());
        assert!(status.is_err_and(|error| error.contains("expected 0")));
        let output =
            run(block(0, "command", &["old"]), 0, "new").map_err(|error| error.to_string());
        assert!(output.is_err_and(|error| error.contains("the output changed")));
        Ok(())
    }

    #[test]
    fn only_the_final_command_uses_the_block_exit_status() -> Result<()> {
        let blocks = verified_blocks("```console verified exit=3\n$ first\n$ last\n```\n")?;
        let mut runner =
            ScriptedCalls::new([(Some(0), "anything".to_owned()), (Some(3), String::new())]);
        run_page(&blocks, |command| {
            runner
                .call(command.to_owned())
                .context("unexpected command")
        })?;
        assert_eq!(runner.calls(), ["first", "last"]);
        let mut failing = ScriptedCalls::new([(Some(3), String::new()), (Some(3), String::new())]);
        assert!(
            run_page(&blocks, |command| failing
                .call(command.to_owned())
                .context("unexpected command"))
            .is_err()
        );
        assert_eq!(failing.calls(), ["first"]);
        Ok(())
    }

    #[test]
    fn an_interrupted_command_and_runner_error_fail_the_page() {
        let block = block(0, "command", &[]);
        let err = run_page(std::slice::from_ref(&block), |_| {
            Ok((None, "killed".to_owned()))
        })
        .unwrap_err();
        assert!(err.to_string().contains("exit status None"));
        let err = run_page(&[block], |_| anyhow::bail!("launch failed")).unwrap_err();
        assert_eq!(err.to_string(), "launch failed");
    }

    type Environment<'a> = [(&'a str, OsString)];

    struct TestHost<F> {
        files: MemoryFileSystem,
        execute: F,
    }

    impl<F> GuideHost for TestHost<F>
    where
        F: FnMut(
            &mut MemoryFileSystem,
            &str,
            &Path,
            &Environment<'_>,
        ) -> Result<(Option<i32>, String)>,
    {
        fn files(&mut self) -> &mut dyn FileSystem {
            &mut self.files
        }
        fn execute(
            &mut self,
            command: &mut Command,
            limit: Duration,
        ) -> Result<(Option<i32>, String)> {
            assert_eq!(command.get_program(), "sh");
            assert_eq!(limit, Duration::from_secs(600));
            let args: Vec<_> = command.get_args().collect();
            assert_eq!(args.len(), 2);
            assert_eq!(args[0], "-c");
            for key in [
                "VLIE_DAEMON_ADDRESS",
                "VLIE_DAEMON_ADDR",
                "VLIE_PATH_MAP",
                "VLIE_LOG",
                "RUST_LOG",
            ] {
                assert!(
                    command
                        .get_envs()
                        .any(|(name, value)| name == key && value.is_none())
                );
            }
            let environment: Vec<_> = command
                .get_envs()
                .filter_map(|(name, value)| {
                    value.map(|value| (name.to_str().unwrap(), value.to_owned()))
                })
                .collect();
            (self.execute)(
                &mut self.files,
                args[1].to_str().unwrap(),
                command.get_current_dir().unwrap(),
                &environment,
            )
        }
    }

    fn fixture() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_directory("checkout/guide/src");
        for project in ["maven", "gradle"] {
            files.put_file(format!("checkout/guide/projects/{project}/kind"), project);
        }
        for name in ["vlie", "vlied"] {
            let binary = PathBuf::from(format!(
                "checkout/bin/{name}{}",
                std::env::consts::EXE_SUFFIX
            ));
            files.put_file(&binary, []);
            files.set_executable(&binary).unwrap();
        }
        files
    }

    fn run(host: &mut dyn GuideHost, projects: &[(&str, &str)]) -> Result<()> {
        let binary = PathBuf::from(format!("checkout/bin/vlie{}", std::env::consts::EXE_SUFFIX));
        run_guide(
            host,
            GuideRun {
                root: Path::new("checkout"),
                scratch: Path::new("scratch"),
                binary: &binary,
                projects,
                required: false,
                inherited_path: OsStr::new("tools"),
                pathext: ".exe;.cmd",
                maven_args: OsStr::new("-o"),
            },
        )
    }

    fn unexpected_command(
        _: &mut MemoryFileSystem,
        command: &str,
        _: &Path,
        _: &Environment<'_>,
    ) -> Result<(Option<i32>, String)> {
        anyhow::bail!("unexpected command {command}")
    }

    #[test]
    fn a_guide_with_no_verified_block_fails() -> Result<()> {
        let mut files = fixture();
        files.put_file("checkout/guide/src/page.md", "```sh\ntrue\n```\n");
        let mut host = TestHost {
            files,
            execute: unexpected_command,
        };
        let error = run(&mut host, &[]).map_err(|error| error.to_string());
        assert_eq!(error, Err("no guide page has a verified block".to_owned()));
        Ok(())
    }

    #[test]
    fn builds_each_project_then_runs_every_page_in_order_in_a_fresh_copy_and_home() -> Result<()> {
        let mut files = fixture();
        files.put_file("checkout/guide/src/b.md", "```console verified\n$ first\n```\n```console verified\n$ second\n$ vlie\nunder test\n```\n");
        files.put_file(
            "checkout/guide/src/nested/a.md",
            "```console verified\n$ nested\n```\n",
        );
        files.put_file(
            "checkout/guide/src/not-markdown.txt",
            "```console verified\n$ ignored\n```\n",
        );
        let mut records = Vec::new();
        let mut host = TestHost {
            files,
            execute: |files: &mut MemoryFileSystem,
                      command: &str,
                      project: &Path,
                      environment: &Environment<'_>| {
                let env = |name| {
                    environment
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, value)| value)
                        .unwrap()
                };
                let home = PathBuf::from(env("HOME"));
                assert_eq!(env("VLIE_SOURCE"), "checkout");
                assert_eq!(env("VLIE_NO_DAEMON"), "1");
                assert_eq!(
                    env("GRADLE_USER_HOME"),
                    Path::new("scratch/gradle").as_os_str()
                );
                assert!(
                    env("MAVEN_ARGS")
                        .to_string_lossy()
                        .starts_with("-o -Dmaven.repo.local=")
                );
                assert_eq!(
                    std::env::split_paths(env("PATH")).next(),
                    Some(PathBuf::from("checkout/bin"))
                );
                assert_eq!(env("XDG_CONFIG_HOME"), home.join(".config").as_os_str());
                match command {
                    "build" => {}
                    "first" => {
                        assert!(files.file_len(&project.join("used")).is_none());
                        files.write(&project.join("used"), b"yes")?;
                    }
                    "second" => assert_eq!(files.read_text(&project.join("used"))?, "yes"),
                    "nested" => assert!(files.file_len(&project.join("used")).is_none()),
                    "vlie" => return Ok((Some(0), "under test\n".to_owned())),
                    _ => anyhow::bail!("unexpected {command}"),
                }
                records.push((
                    format!("{command} {}", files.read_text(&project.join("kind"))?),
                    home,
                ));
                Ok((Some(0), String::new()))
            },
        };
        run(&mut host, &[("maven", "build"), ("gradle", "build")])?;
        assert_eq!(
            records
                .iter()
                .map(|(step, _)| step.as_str())
                .collect::<Vec<_>>(),
            [
                "build maven",
                "build gradle",
                "first maven",
                "second maven",
                "first gradle",
                "second gradle",
                "nested maven",
                "nested gradle",
            ]
        );
        let homes: std::collections::BTreeSet<_> = records.iter().map(|(_, home)| home).collect();
        assert_eq!(homes.len(), 6);
        assert_eq!(records[2].1, records[3].1);
        Ok(())
    }

    #[test]
    fn a_failed_build_prevents_page_execution() {
        let mut files = fixture();
        files.put_file(
            "checkout/guide/src/page.md",
            "```console verified\n$ page\n```\n",
        );
        let mut host = TestHost {
            files,
            execute: |_: &mut MemoryFileSystem, command: &str, _: &Path, _: &Environment<'_>| {
                assert_eq!(command, "build");
                Ok((Some(9), "failure".to_owned()))
            },
        };
        let error = run(&mut host, &[("maven", "build")]).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("the maven project does not build")
        );
    }

    #[test]
    fn a_failed_page_does_not_prevent_later_pages_or_projects() {
        let mut files = fixture();
        files.put_file(
            "checkout/guide/src/a.md",
            "```console verified\n$ first\n```\n",
        );
        files.put_file(
            "checkout/guide/src/b.md",
            "```console verified\n$ second\n```\n",
        );
        let mut calls = Vec::new();
        let mut host = TestHost {
            files,
            execute: |_: &mut MemoryFileSystem,
                      command: &str,
                      project: &Path,
                      _: &Environment<'_>| {
                calls.push((command.to_owned(), project.to_owned()));
                if command == "first" {
                    Ok((Some(1), "failure".to_owned()))
                } else {
                    Ok((Some(0), String::new()))
                }
            },
        };
        let error = run(&mut host, &[("maven", "build"), ("gradle", "build")])
            .unwrap_err()
            .to_string();
        assert!(error.contains("guide/src/a.md (maven)"));
        assert!(error.contains("guide/src/a.md (gradle)"));
        assert_eq!(
            calls
                .iter()
                .map(|(command, _)| command.as_str())
                .collect::<Vec<_>>(),
            ["build", "build", "first", "first", "second", "second"]
        );
    }

    #[test]
    fn optional_unavailable_programs_drop_entire_pages_required_ones_fail() -> Result<()> {
        for required in [false, true] {
            let mut files = fixture();
            files.put_file(
                "checkout/guide/src/a.md",
                "```console verified needs=absent\n$ skipped\n```\n",
            );
            files.put_file(
                "checkout/guide/src/b.md",
                "```console verified needs=available\n$ runnable\n```\n",
            );
            let available =
                PathBuf::from(format!("tools/available{}", std::env::consts::EXE_SUFFIX));
            files.put_file(&available, []);
            files.set_executable(&available)?;
            let mut calls = Vec::new();
            let mut host = TestHost {
                files,
                execute: |_: &mut MemoryFileSystem,
                          command: &str,
                          _: &Path,
                          _: &Environment<'_>| {
                    calls.push(command.to_owned());
                    Ok((Some(0), String::new()))
                },
            };
            let binary =
                PathBuf::from(format!("checkout/bin/vlie{}", std::env::consts::EXE_SUFFIX));
            let result = run_guide(
                &mut host,
                GuideRun {
                    root: Path::new("checkout"),
                    scratch: Path::new("scratch"),
                    binary: &binary,
                    projects: &[("maven", "build")],
                    required,
                    inherited_path: OsStr::new("tools"),
                    pathext: ".exe;.cmd",
                    maven_args: OsStr::new(""),
                },
            );
            if required {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("`absent` is required")
                );
                assert_eq!(calls, ["build"]);
            } else {
                result?;
                assert!(host.files.is_dir(Path::new("scratch/0-maven")));
                assert!(!host.files.is_dir(Path::new("scratch/1-maven")));
                drop(host);
                assert_eq!(calls, ["build", "runnable"]);
            }
        }
        Ok(())
    }

    #[test]
    fn source_copy_and_seed_failures_never_run_an_unprepared_page() {
        for (operation, path, builds) in [
            (FileOperation::Children, "checkout/guide/src", 0),
            (FileOperation::Read, "checkout/guide/src/page.md", 0),
            (FileOperation::Copy, "scratch/build-maven/project", 0),
            (FileOperation::Create, "scratch/build-maven/home", 0),
            (FileOperation::Copy, "scratch/0-maven/project", 1),
            (FileOperation::Write, "scratch/0-maven/home/.vimrc", 1),
        ] {
            let mut files = fixture();
            files.put_file(
                "checkout/guide/src/page.md",
                "```console verified\n$ page\n```\n",
            );
            files.set_failure(operation, path, std::io::ErrorKind::PermissionDenied);
            let mut calls = 0;
            let mut host = TestHost {
                files,
                execute: |_: &mut MemoryFileSystem,
                          command: &str,
                          _: &Path,
                          _: &Environment<'_>| {
                    assert_eq!(command, "build");
                    calls += 1;
                    Ok((Some(0), String::new()))
                },
            };
            assert!(run(&mut host, &[("maven", "build")]).is_err(), "{path}");
            assert_eq!(calls, builds);
        }
    }

    #[test]
    fn a_deleted_or_unreadable_user_configuration_fails() {
        for unreadable in [false, true] {
            let mut files = fixture();
            files.put_file(
                "checkout/guide/src/page.md",
                "```console verified\n$ change\n```\n",
            );
            let mut host = TestHost {
                files,
                execute: |files: &mut MemoryFileSystem,
                          command: &str,
                          project: &Path,
                          _: &Environment<'_>| {
                    if command == "change" {
                        let config = project.with_file_name("home").join(".vimrc");
                        if unreadable {
                            files.set_failure(
                                FileOperation::Read,
                                &config,
                                std::io::ErrorKind::PermissionDenied,
                            );
                        } else {
                            files.remove_file(&config)?;
                        }
                    }
                    Ok((Some(0), String::new()))
                },
            };
            assert!(
                run(&mut host, &[("maven", "build")])
                    .unwrap_err()
                    .to_string()
                    .contains("overwrites")
            );
        }
    }

    #[test]
    fn a_block_whose_program_is_absent_is_skipped_unless_required() -> Result<()> {
        let page = "```console verified needs=present\n$ present\n```\n\
                    ```console verified needs=absent\n$ absent\n```\n";
        let pages = || -> Result<_> { Ok(vec![(PathBuf::from("a.md"), verified_blocks(page)?)]) };
        let available = |program: &str| program == "present";
        let kept = runnable(Path::new(""), pages()?, false, available)?;
        let needs: Vec<_> = kept
            .iter()
            .flat_map(|(_, blocks)| blocks)
            .map(|b| &b.needs)
            .collect();
        assert_eq!(needs, [&["present"]]);
        let error = runnable(Path::new(""), pages()?, true, available).map_err(|e| e.to_string());
        assert_eq!(error, Err("a.md: line 4: `absent` is required".to_owned()));
        Ok(())
    }

    #[test]
    fn a_page_that_overwrites_the_users_configuration_fails() -> Result<()> {
        for file in [
            ".vimrc",
            ".config/emacs/init.el",
            ".config/nvim/init.lua",
            ".config/helix/languages.toml",
        ] {
            for overwrite in [false, true] {
                let mut files = fixture();
                files.put_file(
                    "checkout/guide/src/page.md",
                    "```console verified\n$ change\n```\n",
                );
                let mut host = TestHost {
                    files,
                    execute: |files: &mut MemoryFileSystem,
                              command: &str,
                              project: &Path,
                              _: &Environment<'_>| {
                        if command == "change" {
                            let path = project.with_file_name("home").join(file);
                            if overwrite {
                                files.write(&path, b"added")?;
                            } else {
                                files.append(&path, b"added")?;
                            }
                        }
                        Ok((Some(0), String::new()))
                    },
                };
                let result = run(&mut host, &[("maven", "build")]);
                if overwrite {
                    assert!(
                        result.unwrap_err().to_string().contains("overwrites"),
                        "{file}"
                    );
                } else {
                    result?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn the_binary_under_test_is_a_runnable_vlie_beside_vlied() -> Result<()> {
        let mut files = MemoryFileSystem::default();
        let vlie = PathBuf::from(format!("bin/vlie{}", std::env::consts::EXE_SUFFIX));
        let vlied = PathBuf::from(format!("bin/vlied{}", std::env::consts::EXE_SUFFIX));
        files.put_file("bin/other", []);
        files.set_executable(Path::new("bin/other"))?;
        files.put_file(&vlied, []);
        files.set_executable(&vlied)?;
        assert!(checked_binary(&files, Path::new("bin/other")).is_err());
        assert!(checked_binary(&files, Path::new("bin")).is_err());
        assert!(checked_binary(&files, &vlie).is_err());
        files.put_file(&vlie, "not a program");
        assert!(checked_binary(&files, &vlie).is_err());
        files.set_executable(&vlie)?;
        checked_binary(&files, &vlie)?;
        files.remove_file(&vlied)?;
        assert!(checked_binary(&files, &vlie).is_err());
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn real_shell_adapter_preserves_combined_output_exit_status_and_spawn_failure() -> anyhow::Result<()>
{
    use std::process::Command;
    use std::time::Duration;
    use vlie_xtask_guide::guide::{GuideHost, SystemGuideHost};

    let scratch = tempfile::tempdir()?;
    let mut host = SystemGuideHost::default();
    let mut shell = Command::new("sh");
    shell
        .current_dir(scratch.path())
        .args(["-c", "printf 'first\\n'; printf 'second\\n' >&2; exit 7"]);
    let (status, text) = host.execute(&mut shell, Duration::from_secs(30))?;
    assert_eq!(status, Some(7));
    assert_eq!(text, "first\nsecond\n");
    let mut missing = Command::new(scratch.path().join("no-such-shell"));
    assert!(host.execute(&mut missing, Duration::from_secs(30)).is_err());
    Ok(())
}

mod support {
    use std::path::Path;

    use anyhow::Result;

    use anyhow::ensure;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem, effects::FileSystem};
    use vlie_xtask_guide::guide::support::check;

    const WORKFLOW: &str = ".github/workflows/release-build.yml";
    const OLDEST: &str = "tests/toolchains/sync/mise.toml";
    const VERSIONS: &str = "crates/base/vlie-core/src/version.rs";
    const CLIENTS: &[&str] = &[
        "emacs", "helix", "neovim", "sublime", "vim", "vscode", "zed",
    ];
    const ROOT: &str = "checkout";

    #[test]
    fn the_support_page_matches_its_sources() -> Result<()> {
        let root = vlie_xtask_core::workspace::workspace_root()?;
        check(&root, &OsFiles)
    }

    /// In-memory source fixtures for corruption tests, independent of the
    /// actual repository directory traversal exercised above.
    fn copy_sources() -> Result<MemoryFileSystem> {
        let mut sources = MemoryFileSystem::default();
        macro_rules! source {
            ($file:literal) => {
                sources.put_file(
                    Path::new(ROOT).join($file),
                    include_str!(concat!("../../../../", $file)),
                )
            };
        }
        source!("guide/src/supported-platforms.md");
        source!("SECURITY.md");
        source!("guide/src/SUMMARY.md");
        source!("mise.toml");
        source!(".github/workflows/release-build.yml");
        source!("tests/toolchains/sync/mise.toml");
        source!("crates/base/vlie-core/src/version.rs");
        source!("editors/vscode/package.json");
        source!("editors/neovim/plugin/vlie.lua");
        source!("editors/vim/coc-vlie/package.json");
        source!("editors/emacs/README.md");
        source!("guide/src/editors/emacs.md");
        source!("editors/helix/README.md");
        source!("guide/src/editors/helix.md");
        source!("editors/neovim/README.md");
        source!("guide/src/editors/neovim.md");
        source!("editors/sublime/README.md");
        source!("guide/src/editors/sublime.md");
        source!("editors/vim/README.md");
        source!("guide/src/editors/vim.md");
        source!("editors/vscode/README.md");
        source!("guide/src/editors/vscode.md");
        source!("editors/zed/README.md");
        source!("guide/src/editors/zed.md");
        source!("guide/src/build-tools.md");
        source!("guide/src/cli.md");
        source!("guide/src/coding-agents.md");
        source!("guide/src/configuration.md");
        source!("guide/src/containers-and-ci.md");
        source!("guide/src/daemon.md");
        source!("guide/src/editors.md");
        source!("guide/src/getting-started.md");
        source!("guide/src/index.md");
        source!("guide/src/languages/java.md");
        source!("guide/src/languages/kotlin.md");
        source!("guide/src/refactoring.md");
        source!("guide/src/scripts-and-rules.md");
        check(Path::new(ROOT), &sources)?;
        Ok(sources)
    }

    fn replace(root: &mut MemoryFileSystem, file: &str, from: &str, to: &str) -> Result<()> {
        let path = Path::new(ROOT).join(file);
        let text = root.read_text(&path)?;
        ensure!(text.contains(from), "{file} lacks `{from}`");
        root.put_file(path, text.replacen(from, to, 1));
        Ok(())
    }

    #[test]
    fn guide_command_checks_sources_before_choosing_an_explicit_or_default_binary() -> Result<()> {
        use clap::Parser;
        use vlie_xtask_guide::guide::{GuideTestArgs, check_command};
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            args: GuideTestArgs,
        }
        let root = Path::new("checkout");
        let sources = copy_sources()?;
        let args = Cli::parse_from(["guide", "--pages-only", "--vlie", "ignored"]);
        check_command(args.args, root, &sources, |_| {
            panic!("a pages-only command must not request execution")
        })?;
        let args = Cli::parse_from(["guide", "--vlie", "custom/vlie"]);
        check_command(args.args, root, &sources, |binary| {
            assert_eq!(binary, Path::new("custom/vlie"));
            Ok(())
        })?;
        let args = Cli::parse_from(["guide"]);
        check_command(args.args, root, &sources, |binary| {
            assert_eq!(
                binary,
                root.join("target/debug")
                    .join(format!("vlie{}", std::env::consts::EXE_SUFFIX))
            );
            Ok(())
        })?;
        let mut bad = copy_sources()?;
        bad.remove_file(&Path::new(ROOT).join(WORKFLOW))?;
        let args = Cli::parse_from(["guide"]);
        assert!(
            check_command(args.args, root, &bad, |_| panic!(
                "source checking must precede execution"
            ))
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn invalid_platform_matrices_report_the_source_error() -> Result<()> {
        let workflow = |entries: &str, environment: &str| {
            format!(
                "jobs:\n  build:\n    strategy:\n      matrix:\n        include: {entries}\n    env: {environment}\n"
            )
        };
        for (contents, expected) in [
            (workflow("[]", "{}"), "no platform"),
            (
                workflow(
                    "[{platform: windows-x64, target: x86_64-pc-windows-msvc, runner: runner}]",
                    "{}",
                ),
                "unknown platform",
            ),
            (
                workflow(
                    "[{platform: darwin-arm64, target: aarch64-apple-darwin, runner: runner}]",
                    "{}",
                ),
                "no `MACOSX_DEPLOYMENT_TARGET`",
            ),
            (
                workflow(
                    "[{platform: win32-x64, target: x86_64-pc-windows-msvc, runner: runner}, {platform: win32-x64, target: x86_64-pc-windows-msvc, runner: runner}]",
                    "{}",
                ),
                "duplicate platform",
            ),
        ] {
            let mut sources = copy_sources()?;
            sources.put_file(Path::new(ROOT).join(WORKFLOW), contents);
            let error = check(Path::new(ROOT), &sources).unwrap_err();
            assert!(error.to_string().contains(expected), "{error:#}");
        }
        Ok(())
    }

    #[test]
    fn malformed_version_pins_and_missing_support_sections_are_diagnosed() -> Result<()> {
        for (file, contents, expected) in [
            (VERSIONS, "not the version source", "nothing matches"),
            (OLDEST, "java = \"unrecognized\"", "nothing matches"),
            ("editors/vscode/package.json", "invalid json", "parsing"),
            ("editors/vscode/package.json", "{}", "no `/engines/vscode`"),
            (
                "editors/vim/coc-vlie/package.json",
                "{\"engines\": {\"coc\": \"0.0.82\"}}",
                "is not a `^` range",
            ),
            (
                "SECURITY.md",
                "## Supported versions\nNo table.\n",
                "no supported versions table",
            ),
        ] {
            let mut sources = copy_sources()?;
            sources.put_file(Path::new(ROOT).join(file), contents);
            let error = check(Path::new(ROOT), &sources).unwrap_err();
            assert!(error.to_string().contains(expected), "{file}: {error:#}");
        }
        Ok(())
    }

    #[test]
    fn a_changed_source_fails_the_check() -> Result<()> {
        let flow_entry = "include:\n          - { platform: linux-x64-glibc, \
                          target: x86_64-unknown-linux-gnu, runner: ubuntu-22.04 }\n";
        for (file, from, to) in [
            (WORKFLOW, "platform: win32-arm64", "platform: win32-x86"),
            (
                WORKFLOW,
                "platform: linux-x64-glibc",
                "platform: linux-x64-glibc-extra",
            ),
            (
                WORKFLOW,
                "target: aarch64-apple-darwin",
                "target: x86_64-apple-darwin",
            ),
            (WORKFLOW, "include:\n", flow_entry),
            (WORKFLOW, "runner: ubuntu-22.04\n", "runner: ubuntu-24.04\n"),
            (WORKFLOW, r#"TARGET: "11.0""#, r#"TARGET: "12.0""#),
            (VERSIONS, "JavaVersion(8)", "JavaVersion(7)"),
            (
                VERSIONS,
                "LATEST: JavaVersion = JavaVersion(27)",
                "LATEST: JavaVersion = JavaVersion(28)",
            ),
            (
                VERSIONS,
                "MIN: KotlinVersion = KotlinVersion::new(2, 0)",
                "MIN: KotlinVersion = KotlinVersion::new(2, 1)",
            ),
            (
                VERSIONS,
                "V2_5: KotlinVersion = KotlinVersion::new(2, 5)",
                "V2_5: KotlinVersion = KotlinVersion::new(2, 6)",
            ),
            ("mise.toml", "temurin-27.", "temurin-28."),
            ("mise.toml", "gradle = \"", "gradle = \"1"),
            ("mise.toml", "maven = \"", "maven = \"1"),
            (OLDEST, "gradle = \"5.5.1", "gradle = \"5.6"),
            (OLDEST, "temurin-11.", "temurin-17."),
            (
                "editors/vscode/package.json",
                r#""vscode": "^"#,
                r#""vscode": "^9"#,
            ),
            ("editors/neovim/plugin/vlie.lua", "nvim-0.11", "nvim-0.12"),
            (
                "editors/vim/coc-vlie/package.json",
                r#""coc": "^"#,
                r#""coc": "^9"#,
            ),
            (
                "SECURITY.md",
                "including pre-releases",
                "except pre-releases",
            ),
        ] {
            let mut copy = copy_sources()?;
            replace(&mut copy, file, from, to)?;
            assert!(
                check(Path::new(ROOT), &copy).is_err(),
                "{file}: `{to}` passed"
            );
        }
        Ok(())
    }

    #[test]
    fn a_platform_with_an_unrecognized_suffix_is_rejected_at_the_source() -> Result<()> {
        let mut sources = copy_sources()?;
        replace(
            &mut sources,
            WORKFLOW,
            "platform: linux-x64-glibc",
            "platform: linux-x64-glibc-extra",
        )?;
        let error = check(Path::new(ROOT), &sources).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unknown platform `linux-x64-glibc-extra`")
        );
        Ok(())
    }

    #[test]
    fn a_missing_or_malformed_support_source_names_the_failure() -> Result<()> {
        let mut sources = copy_sources()?;
        sources.remove_file(&Path::new(ROOT).join(WORKFLOW))?;
        assert!(
            check(Path::new(ROOT), &sources)
                .unwrap_err()
                .to_string()
                .contains(WORKFLOW)
        );
        sources.put_file(Path::new(ROOT).join(WORKFLOW), "invalid");
        assert!(
            check(Path::new(ROOT), &sources)
                .unwrap_err()
                .to_string()
                .contains("parsing")
        );
        Ok(())
    }

    #[test]
    fn a_client_without_its_guide_page_fails_the_check() -> Result<()> {
        let mut added = copy_sources()?;
        added.put_directory(Path::new(ROOT).join("editors/kate"));
        let error = check(Path::new(ROOT), &added).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("guide/src/editors/kate.md")));

        let summary = "guide/src/SUMMARY.md";
        let readme = "editors/vim/README.md";
        let entry = "  - [Zed](editors/zed.md)";
        let link = "[setup page](https://vlie.dev/editors/vim)";
        for (file, from, to) in [
            (summary, "(editors/zed.md)", "(zed.md)"),
            (summary, entry, "<!-- - [Zed](editors/zed.md) -->"),
            (summary, entry, "\n```\n- [Zed](editors/zed.md)\n```\n"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/vim"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/editors/vimium"),
            (
                readme,
                "vlie.dev/editors/vim",
                "vlie.dev/editors/vim/unrelated",
            ),
            (
                readme,
                link,
                "<!-- [setup page](https://vlie.dev/editors/vim) -->",
            ),
            (readme, link, "`[setup page](https://vlie.dev/editors/vim)`"),
        ] {
            let mut copy = copy_sources()?;
            replace(&mut copy, file, from, to)?;
            assert!(
                check(Path::new(ROOT), &copy).is_err(),
                "{file}: `{to}` passed"
            );
        }

        let mut removed = copy_sources()?;
        removed.remove_file(&Path::new(ROOT).join("guide/src/editors/helix.md"))?;
        assert!(
            check(Path::new(ROOT), &removed).is_err(),
            "a removed page passed"
        );
        Ok(())
    }

    #[test]
    fn an_added_or_removed_editor_client_fails_the_check() -> Result<()> {
        let mut added = copy_sources()?;
        added.put_directory(Path::new(ROOT).join("editors/kate"));
        added.put_file(Path::new(ROOT).join("editors/kate/README.md"), "# Kate\n");
        assert!(
            check(Path::new(ROOT), &added).is_err(),
            "an added client passed"
        );

        for client in CLIENTS {
            let mut removed = copy_sources()?;
            removed.remove_file(&Path::new(ROOT).join(format!("editors/{client}/README.md")))?;
            assert!(
                check(Path::new(ROOT), &removed).is_err(),
                "removing {client} passed"
            );
        }
        Ok(())
    }

    #[test]
    fn an_unlisted_guide_page_fails_the_check() -> Result<()> {
        let mut copy = copy_sources()?;
        copy.put_file(Path::new(ROOT).join("guide/src/orphan.md"), "# Orphan\n");
        let error = check(Path::new(ROOT), &copy).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("orphan.md")));
        Ok(())
    }
}
