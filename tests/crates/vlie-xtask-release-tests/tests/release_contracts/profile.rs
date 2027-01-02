// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::profile::*;

    #[test]
    fn each_scenario_gets_the_weight_that_makes_it_count_the_same() {
        assert_eq!(weights(&[9000, 300, 2000]).unwrap(), [1, 30, 5]);
        assert_eq!(weights(&[7, 7, 7]).unwrap(), [1, 1, 1]);
        assert_eq!(weights(&[1, u64::MAX]).unwrap(), [u64::MAX, 1]);
    }

    #[test]
    fn the_total_count_is_a_line_of_the_summary() {
        let summary = "Instrumentation level: IR\nTotal functions: 3\nTotal count: 42\n";
        assert_eq!(total_count(summary), Some(42));
        assert_eq!(total_count("Total functions: 3\n"), None);
    }
}

#[test]
fn weights_round_at_half_without_overflow_and_refuse_zero_counts() {
    use vlie_xtask_release::pgo::profile::weights;

    assert_eq!(weights(&[u64::MAX, 2]).unwrap(), [1, 1_u64 << 63]);
    assert_eq!(weights(&[11, 4, 5]).unwrap(), [1, 3, 2]);
    assert_eq!(weights(&[]).unwrap(), Vec::<u64>::new());
    assert!(weights(&[1, 0]).is_err());
    assert!(weights(&[0]).is_err());
}

#[test]
fn a_profile_summary_requires_a_single_valid_count_value() {
    use vlie_xtask_release::pgo::profile::total_count;

    assert_eq!(total_count("Total count:  0 \r\n"), Some(0));
    for text in [
        " Total count: 1",
        "Total count: -1",
        "Total count: text",
        "Total count: 18446744073709551616",
    ] {
        assert_eq!(total_count(text), None, "{text}");
    }
}

mod merge {
    use anyhow::Result;
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
        process::Command,
    };
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_release::pgo::profile::{MergePlan, Profiles, merge_profiles};

    struct ProfileIo {
        directories: ScriptedCalls<PathBuf, Result<Vec<PathBuf>>>,
        merges: ScriptedCalls<(OsString, Vec<OsString>), Result<()>>,
        summaries: ScriptedCalls<(OsString, Vec<OsString>), Result<String>>,
        nonempty: ScriptedCalls<PathBuf, bool>,
    }

    fn request(command: &Command) -> (OsString, Vec<OsString>) {
        (
            command.get_program().to_owned(),
            command.get_args().map(ToOwned::to_owned).collect(),
        )
    }

    impl Profiles for ProfileIo {
        fn entries(&mut self, directory: &Path) -> Result<Vec<PathBuf>> {
            self.directories.call(directory.to_owned()).unwrap()
        }

        fn merge(&mut self, command: &mut Command) -> Result<()> {
            self.merges.call(request(command)).unwrap()
        }

        fn summary(&mut self, command: &mut Command) -> Result<String> {
            self.summaries.call(request(command)).unwrap()
        }

        fn nonempty(&mut self, path: &Path) -> bool {
            self.nonempty.call(path.to_owned()).unwrap()
        }
    }

    fn plan() -> MergePlan<'static> {
        MergePlan {
            tool: Path::new("llvm-profdata"),
            profiles: Path::new("profiles"),
            output: Path::new("final.profdata"),
        }
    }

    fn directory(name: &str) -> Vec<PathBuf> {
        let path = Path::new("profiles").join(name);
        vec![
            path.join("b.profraw"),
            path.join("not-a-profile.txt"),
            path.join("a.profraw"),
        ]
    }

    fn successful(nonempty: bool) -> ProfileIo {
        ProfileIo {
            directories: ScriptedCalls::new(["cli", "lsp", "mcp"].map(|name| Ok(directory(name)))),
            merges: ScriptedCalls::new((0..4).map(|_| Ok(()))),
            summaries: ScriptedCalls::new(
                [900, 45, 50].map(|count| Ok(format!("Total count: {count}\n"))),
            ),
            nonempty: ScriptedCalls::new([nonempty]),
        }
    }

    #[test]
    fn llvm_merge_filters_raw_files_and_weights_each_scenario_after_its_summary() {
        let mut io = successful(true);
        merge_profiles(&plan(), &mut io).unwrap();
        assert_eq!(
            io.directories.calls(),
            &["cli", "lsp", "mcp"].map(|name| Path::new("profiles").join(name))
        );
        assert_eq!(io.merges.calls().len(), 4);
        assert_eq!(io.summaries.calls().len(), 3);
        for (index, scenario) in ["cli", "lsp", "mcp"].iter().enumerate() {
            let raw = Path::new("profiles").join(scenario);
            let merged = Path::new("profiles").join(format!("{scenario}.profdata"));
            let expected = vec![
                OsString::from("merge"),
                OsString::from(format!("--output={}", merged.display())),
                raw.join("a.profraw").into_os_string(),
                raw.join("b.profraw").into_os_string(),
            ];
            assert_eq!(
                io.merges.calls()[index],
                (OsString::from("llvm-profdata"), expected)
            );
            assert_eq!(
                io.summaries.calls()[index],
                (
                    OsString::from("llvm-profdata"),
                    vec![
                        OsString::from("show"),
                        OsString::from("--detailed-summary"),
                        merged.into_os_string()
                    ]
                )
            );
        }
        let mut weighted: Vec<OsString> = vec!["merge".into(), "--output=final.profdata".into()];
        for (scenario, weight) in [("cli", 1), ("lsp", 20), ("mcp", 18)] {
            weighted.push(
                format!(
                    "--weighted-input={weight},{}",
                    Path::new("profiles")
                        .join(format!("{scenario}.profdata"))
                        .display()
                )
                .into(),
            );
        }
        assert_eq!(
            io.merges.calls()[3],
            (OsString::from("llvm-profdata"), weighted)
        );
        assert_eq!(io.nonempty.calls(), &[PathBuf::from("final.profdata")]);
    }

    #[test]
    fn llvm_merge_rejects_missing_profiles_zero_counts_and_unwritten_output() {
        let mut io = ProfileIo {
            directories: ScriptedCalls::new([Ok(vec![PathBuf::from("wrong.txt")])]),
            merges: ScriptedCalls::new([]),
            summaries: ScriptedCalls::new([]),
            nonempty: ScriptedCalls::new([]),
        };
        let error = merge_profiles(&plan(), &mut io).unwrap_err().to_string();
        assert!(error.contains("no .profraw files"));
        assert!(io.merges.calls().is_empty());

        for summary in ["Total count: 0", "Total count: nonsense", "No counts"] {
            let mut io = ProfileIo {
                directories: ScriptedCalls::new([Ok(directory("cli"))]),
                merges: ScriptedCalls::new([Ok(())]),
                summaries: ScriptedCalls::new([Ok(summary.to_owned())]),
                nonempty: ScriptedCalls::new([]),
            };
            let error = merge_profiles(&plan(), &mut io).unwrap_err().to_string();
            assert!(error.contains("the cli profile counted nothing"), "{error}");
            assert_eq!(io.merges.calls().len(), 1);
            assert!(io.nonempty.calls().is_empty());
        }

        let mut io = successful(false);
        assert!(
            merge_profiles(&plan(), &mut io)
                .unwrap_err()
                .to_string()
                .contains("wrote no profile")
        );
        assert_eq!(io.merges.calls().len(), 4);
    }

    #[test]
    fn llvm_merge_stops_on_directory_merge_or_summary_errors() {
        let mut io = ProfileIo {
            directories: ScriptedCalls::new([Err(anyhow::anyhow!("listing failed"))]),
            merges: ScriptedCalls::new([]),
            summaries: ScriptedCalls::new([]),
            nonempty: ScriptedCalls::new([]),
        };
        assert_eq!(
            merge_profiles(&plan(), &mut io).unwrap_err().to_string(),
            "listing failed"
        );
        assert!(io.merges.calls().is_empty());
        let mut io = ProfileIo {
            directories: ScriptedCalls::new([Ok(directory("cli"))]),
            merges: ScriptedCalls::new([Err(anyhow::anyhow!("merge failed"))]),
            summaries: ScriptedCalls::new([]),
            nonempty: ScriptedCalls::new([]),
        };
        assert_eq!(
            merge_profiles(&plan(), &mut io).unwrap_err().to_string(),
            "merge failed"
        );
        assert!(io.summaries.calls().is_empty());
        let mut io = ProfileIo {
            directories: ScriptedCalls::new([Ok(directory("cli"))]),
            merges: ScriptedCalls::new([Ok(())]),
            summaries: ScriptedCalls::new([Err(anyhow::anyhow!("summary failed"))]),
            nonempty: ScriptedCalls::new([]),
        };
        assert_eq!(
            merge_profiles(&plan(), &mut io).unwrap_err().to_string(),
            "summary failed"
        );
        assert_eq!(io.directories.calls().len(), 1);
        assert!(io.nonempty.calls().is_empty());
    }
}

mod train {
    use crate::ports::{ScriptedCommands, output};
    use std::{ffi::OsStr, path::Path};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
    use vlie_xtask_release::{
        pgo::profile::{profdata_tool, total_count, train_profiles},
        release::pgo_train::{FilterArgs, SCENARIOS},
    };

    #[test]
    fn training_clears_the_old_directory_and_requires_a_nonempty_raw_profile_per_scenario() {
        let mut files = MemoryFileSystem::default();
        files.put_file("/engine", "binary");
        files.set_executable(Path::new("/engine")).unwrap();
        files.put_file("/profiles/old.profraw", "old");
        for missing in [None, Some("cli"), Some("lsp"), Some("mcp")] {
            let result = train_profiles(
                &mut files,
                Path::new("/engine"),
                Path::new("/profiles"),
                &FilterArgs {
                    half: true,
                    ..FilterArgs::default()
                },
                |files, args| {
                    assert!(args.parallel && args.filter.half);
                    assert_eq!(args.profiles.as_deref(), Some(Path::new("/profiles")));
                    assert!(files.file_len(Path::new("/profiles/old.profraw")).is_none());
                    for scenario in SCENARIOS {
                        let directory = Path::new("/profiles").join(scenario);
                        files.create_dir_all(&directory)?;
                        files.write(&directory.join("irrelevant.txt"), b"content")?;
                        files.write(
                            &directory.join("vlie.profraw"),
                            if Some(scenario) == missing {
                                b""
                            } else {
                                b"profile"
                            },
                        )?;
                    }
                    Ok(())
                },
            );
            assert_eq!(result.is_err(), missing.is_some(), "{missing:?}");
        }
        files.remove_tree(Path::new("/profiles")).unwrap();
        files.put_symlink("/profiles", "/elsewhere");
        assert!(
            train_profiles(
                &mut files,
                Path::new("/engine"),
                Path::new("/profiles"),
                &FilterArgs::default(),
                |_, _| panic!("train")
            )
            .is_err()
        );
    }

    #[test]
    fn training_validation_and_failed_effects_stop_before_profile_checks() {
        let mut files = MemoryFileSystem::default();
        let binary = Path::new("/engine");
        let profiles = Path::new("/profiles");
        assert!(
            train_profiles(
                &mut files,
                binary,
                profiles,
                &FilterArgs::default(),
                |_, _| panic!("train")
            )
            .is_err()
        );
        files.put_file(binary, "binary");
        files.set_executable(binary).unwrap();
        let filter = FilterArgs {
            project: Some("not-a-project".into()),
            ..FilterArgs::default()
        };
        assert!(
            train_profiles(&mut files, binary, profiles, &filter, |_, _| panic!(
                "train"
            ))
            .is_err()
        );
        assert!(!files.is_dir(profiles));
        let error = train_profiles(
            &mut files,
            binary,
            profiles,
            &FilterArgs::default(),
            |_, _| anyhow::bail!("engine failed"),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "engine failed");
        assert!(total_count("Total count: 3\nTotal count: 4").is_none());
        assert!(total_count("Total count: +3").is_none());
    }

    #[test]
    fn the_rust_toolchain_supplies_profdata_unless_overridden() {
        let mut files = MemoryFileSystem::default();
        let tool = Path::new("/rust/lib/rustlib/host/bin")
            .join(format!("llvm-profdata{}", std::env::consts::EXE_SUFFIX));
        files.put_file(&tool, "binary");
        let mut commands = ScriptedCommands::new([]);
        assert_eq!(
            profdata_tool(&files, &mut commands, Some(OsStr::new("/custom"))).unwrap(),
            Path::new("/custom")
        );
        assert!(commands.calls().is_empty());
        let mut commands =
            ScriptedCommands::new([output(0, "/rust\n", ""), output(0, "host: host\n", "")]);
        assert_eq!(profdata_tool(&files, &mut commands, None).unwrap(), tool);
        assert_eq!(commands.calls()[0].args, ["--print", "sysroot"]);
        assert_eq!(commands.calls()[1].args, ["-vV"]);
        for version in ["no host", "host: ", "host: ../other", "host: missing"] {
            let mut commands =
                ScriptedCommands::new([output(0, "/rust\n", ""), output(0, version, "")]);
            assert!(
                profdata_tool(&files, &mut commands, Some(OsStr::new(""))).is_err(),
                "{version}"
            );
        }
        let mut commands = ScriptedCommands::new([output(1, "", "bad rustc")]);
        assert!(profdata_tool(&files, &mut commands, None).is_err());
        assert_eq!(commands.calls().len(), 1);
    }
}
