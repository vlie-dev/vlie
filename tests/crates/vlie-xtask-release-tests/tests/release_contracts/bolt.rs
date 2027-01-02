// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_release::pgo::bolt::*;

    #[test]
    fn every_profile_of_a_run_is_merged() {
        let mut files = MemoryFileSystem::default();
        let directory = Path::new("/scratch");
        for name in [
            "profile.fdata.12",
            "profile.fdata",
            "merged.fdata",
            "vlied",
            "profile.fdata.partial",
        ] {
            files.put_file(directory.join(name), "raw profile");
        }
        files.put_file(directory.join("profile.fdata.13"), "");
        files.put_directory(directory.join("profile.fdata.14"));
        files.put_symlink(
            directory.join("profile.fdata.15"),
            directory.join("profile.fdata"),
        );
        assert_eq!(
            written_profiles(&files, directory).unwrap(),
            ["profile.fdata", "profile.fdata.12"].map(|name| directory.join(name))
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_engine_is_replaced_whole_and_keeps_its_permissions() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = tempfile::tempdir().unwrap();
        let [engine, link, before, optimized] =
            ["vlied", "link", "before", "optimized"].map(|name| dir.path().join(name));
        fs::write(&engine, "old").unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o750)).unwrap();
        symlink("vlied", &link).unwrap();
        // A second name of the old file, which a copy into it would change.
        fs::hard_link(&engine, &before).unwrap();
        fs::write(&optimized, "new").unwrap();
        let files = || fs::read_dir(dir.path()).unwrap().count();

        assert!(replace(&engine, &dir.path().join("missing")).is_err());
        assert_eq!(fs::read_to_string(&engine).unwrap(), "old");
        assert_eq!(files(), 4, "a failure leaves no copy");

        replace(&link, &optimized).unwrap();
        assert_eq!(fs::read_to_string(&engine).unwrap(), "new");
        assert_eq!(fs::read_to_string(&before).unwrap(), "old");
        assert!(link.is_symlink());
        let mode = fs::metadata(&engine).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);
        assert_eq!(files(), 4);
    }

    #[test]
    fn an_elf_file_is_known_by_its_first_bytes() {
        for (bytes, expected) in [
            (&b"\x7fELF\x02"[..], true),
            (b"\x7fEL", false),
            (b"\xcf\xfa\xed\xfe", false),
            (b"", false),
        ] {
            assert_eq!(is_elf(bytes).unwrap(), expected);
        }
        assert!(!is_elf(std::io::repeat(0)).unwrap());
    }
}

mod workflow {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use anyhow::Result;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_release::{pgo::bolt::*, release::pgo_train::RunArgs};

    use crate::ports::{ScriptedCommands, output};

    #[derive(Default)]
    struct Training {
        empty: bool,
        no_merge_output: bool,
        fail: bool,
        trained: Vec<(bool, Option<PathBuf>, Option<PathBuf>)>,
        merged: Vec<PathBuf>,
    }

    impl BoltTraining for Training {
        fn train(&mut self, files: &mut dyn FileSystem, args: &RunArgs) -> Result<()> {
            assert!(args.filter.bolt);
            self.trained.push((
                args.parallel,
                args.static_profile.clone(),
                args.merge_fdata.clone(),
            ));
            if self.fail {
                anyhow::bail!("training failed");
            }
            if !self.empty {
                files.write(Path::new("/scratch/profile.fdata.2"), b"profile")?;
                files.write(Path::new("/scratch/profile.fdata.1"), b"profile")?;
            }
            Ok(())
        }

        fn merge(
            &mut self,
            files: &mut dyn FileSystem,
            command: &mut Command,
            output: &Path,
        ) -> Result<()> {
            assert_eq!(command.get_program(), "merge-fdata");
            self.merged = command.get_args().map(PathBuf::from).collect();
            if !self.no_merge_output {
                files.write(output, b"merged")?;
            }
            Ok(())
        }
    }

    fn plan() -> BoltPlan<'static> {
        BoltPlan {
            binary: Path::new("/engine"),
            bolt: Path::new("llvm-bolt"),
            merge_fdata: Path::new("merge-fdata"),
            work: Path::new("/scratch"),
        }
    }

    fn fixture() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file("/engine", "old");
        files.put_file("/scratch/vlied.instrumented", "instrumented");
        files.put_file("/scratch/vlied.bolted", "new");
        files
    }

    #[test]
    fn static_and_dynamic_engines_get_their_own_instrumentation_and_training() {
        for (header, static_binary) in [("LOAD\n  INTERP\n", false), ("LOAD\n", true)] {
            let mut files = fixture();
            let mut training = Training::default();
            let mut commands = ScriptedCommands::new([
                output(0, header, ""),
                output(0, "", ""),
                output(0, "", ""),
                output(0, "", ""),
            ]);
            assert_eq!(
                optimize(&mut files, &mut commands, &mut training, &plan()).unwrap(),
                Path::new("/scratch/vlied.bolted")
            );
            assert_eq!(
                training.trained,
                [(
                    !static_binary,
                    static_binary.then(|| PathBuf::from("/scratch/profile.fdata")),
                    static_binary.then(|| PathBuf::from("merge-fdata"))
                )]
            );
            assert_eq!(
                training.merged,
                [
                    PathBuf::from("/scratch/profile.fdata.1"),
                    PathBuf::from("/scratch/profile.fdata.2")
                ]
            );
            let calls = commands.calls();
            assert_eq!(calls[0].args, ["-lW", "/engine"]);
            let args = &calls[1].args;
            assert!(args.contains(&"-instrumentation-file=/scratch/profile.fdata".into()));
            assert_eq!(
                args.contains(&"-instrumentation-file-append-pid".into()),
                !static_binary
            );
            assert_eq!(
                args.contains(&"-instrumentation-sleep-time=1".into()),
                static_binary
            );
            assert_eq!(
                args.contains(&"-instrumentation-no-counters-clear".into()),
                static_binary
            );
            assert!(
                calls[2]
                    .args
                    .contains(&"-data=/scratch/merged.fdata".into())
            );
            assert!(calls[2].args.contains(&"-split-eh".into()));
            assert_eq!(calls[3].args, ["--build-id"]);
            assert_eq!(files.read_bytes(Path::new("/engine")).unwrap(), b"old");
        }
    }

    #[test]
    fn failures_end_the_bolt_workflow_before_replacing_the_engine() {
        for (fail, empty, missing_merge, statuses, calls) in [
            (false, false, false, vec![1], 1),
            (false, false, false, vec![0, 1], 2),
            (true, false, false, vec![0, 0], 2),
            (false, true, false, vec![0, 0], 2),
            (false, false, true, vec![0, 0], 2),
            (false, false, false, vec![0, 0, 1], 3),
            (false, false, false, vec![0, 0, 0, 1], 4),
        ] {
            let mut files = fixture();
            let mut training = Training {
                fail,
                empty,
                no_merge_output: missing_merge,
                ..Training::default()
            };
            let mut commands = ScriptedCommands::new(
                statuses
                    .into_iter()
                    .map(|code| output(code, "LOAD\n", "failed")),
            );
            assert!(optimize(&mut files, &mut commands, &mut training, &plan()).is_err());
            assert_eq!(commands.calls().len(), calls);
            assert_eq!(files.read_bytes(Path::new("/engine")).unwrap(), b"old");
        }
    }

    #[test]
    fn tools_use_explicit_then_path_then_newest_executable_llvm() {
        let mut files = MemoryFileSystem::default();
        let lib = Path::new("/usr/lib");
        for version in ["9", "20", "21", "unversioned"] {
            let tool = lib.join(format!("llvm-{version}/bin/llvm-bolt"));
            files.put_file(&tool, "tool");
            if version != "21" {
                files.set_executable(&tool).unwrap();
            }
        }
        assert_eq!(
            locate_tool(&files, "llvm-bolt", None, None, lib).unwrap(),
            lib.join("llvm-20/bin/llvm-bolt")
        );
        assert_eq!(
            locate_tool(&files, "llvm-bolt", None, Some("/path/bolt".into()), lib).unwrap(),
            Path::new("/path/bolt")
        );
        assert_eq!(
            locate_tool(
                &files,
                "llvm-bolt",
                Some("/explicit/bolt".into()),
                Some("/path/bolt".into()),
                lib
            )
            .unwrap(),
            Path::new("/explicit/bolt")
        );
        assert!(locate_tool(&files, "merge-fdata", None, None, lib).is_err());
    }
}
