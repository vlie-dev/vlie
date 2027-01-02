// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `write_executable` and `copy_executable`
//! (`lib.rs`).

#[cfg(unix)]
mod unix_programs {
    use std::fs::{self, OpenOptions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    use vlie_test_support::{copy_executable, write_executable};

    fn output(program: &Path) -> String {
        let output = Command::new(program).output().expect("the program runs");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn a_written_program_runs_while_other_threads_start_processes() {
        let dir = tempfile::tempdir().expect("a directory");
        std::thread::scope(|threads| {
            for thread in 0..8 {
                let program = dir.path().join(format!("program-{thread}"));
                let copy = dir.path().join(format!("copy-{thread}"));
                threads.spawn(move || {
                    for _ in 0..50 {
                        write_executable(&program, "#!/bin/sh\necho ran\n").expect("written");
                        assert_eq!(output(&program), "ran\n");
                        copy_executable(&program, &copy).expect("copied");
                        assert_eq!(output(&copy), "ran\n");
                    }
                });
            }
        });
    }

    #[test]
    fn a_file_still_open_for_writing_is_replaced() {
        let dir = tempfile::tempdir().expect("a directory");
        let program = dir.path().join("program");
        write_executable(&program, "#!/bin/sh\necho old\n").expect("written");
        let held = OpenOptions::new()
            .append(true)
            .open(&program)
            .expect("open");
        write_executable(&program, "#!/bin/sh\necho new\n").expect("replaced");
        assert_eq!(output(&program), "new\n");
        drop(held);
    }

    #[test]
    fn a_write_into_a_missing_directory_fails_naming_path() {
        let dir = tempfile::tempdir().expect("a directory");
        let program = dir.path().join("missing/program");
        let err = write_executable(&program, "#!/bin/sh\n").unwrap_err();
        assert!(
            err.to_string().contains(&program.display().to_string()),
            "{err}"
        );
    }

    #[test]
    fn a_copy_replaces_a_file_still_open_for_writing() {
        let dir = tempfile::tempdir().expect("a directory");
        let source = dir.path().join("source");
        let program = dir.path().join("program");
        write_executable(&source, "#!/bin/sh\necho new\n").expect("written");
        write_executable(&program, "#!/bin/sh\necho old\n").expect("written");
        let held = OpenOptions::new()
            .append(true)
            .open(&program)
            .expect("open");
        copy_executable(&source, &program).expect("replaced");
        assert_eq!(output(&program), "new\n");
        drop(held);
    }

    #[test]
    fn a_copy_of_a_missing_file_or_into_missing_dir_fails() {
        let dir = tempfile::tempdir().expect("a directory");
        let copy = dir.path().join("copy");
        assert!(copy_executable(dir.path().join("missing"), &copy).is_err());

        let source = dir.path().join("source");
        write_executable(&source, "#!/bin/sh\n").expect("written");
        assert!(copy_executable(&source, dir.path().join("missing/copy")).is_err());
    }

    #[test]
    fn a_relative_path_that_starts_with_a_hyphen_is_written_and_copied() {
        let dir = tempfile::Builder::new()
            .prefix("-program")
            .tempdir_in(".")
            .expect("a directory");
        let relative = Path::new(dir.path().file_name().expect("a name"));
        let program = relative.join("program");
        write_executable(&program, "#!/bin/sh\necho ran\n").expect("written");
        copy_executable(&program, relative.join("copy")).expect("copied");
        assert_eq!(output(&dir.path().join("copy")), "ran\n");
    }

    #[test]
    fn paths_with_spaces_empty_payloads_and_binary_bytes_round_trip_with_mode_755() {
        let dir = tempfile::tempdir().expect("a directory");
        let spaced = dir.path().join("my tool script.sh");
        write_executable(&spaced, "#!/bin/sh\necho spaced\n").expect("written");
        assert_eq!(output(&spaced), "spaced\n");
        let mode = fs::metadata(&spaced).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);

        // Overwriting with shorter and then empty/binary bytes replaces completely.
        let bin = dir.path().join("payload.bin");
        let bytes: Vec<u8> = (0u8..=255).collect();
        write_executable(&bin, &bytes).expect("binary");
        assert_eq!(fs::read(&bin).unwrap(), bytes);

        let copied = dir.path().join("copied payload.bin");
        copy_executable(&bin, &copied).expect("copied binary");
        assert_eq!(fs::read(&copied).unwrap(), bytes);

        write_executable(&bin, b"").expect("empty");
        assert_eq!(fs::read(&bin).unwrap(), b"");
    }

    #[test]
    fn a_program_is_written_and_copied_with_an_empty_path() {
        const PROBE: &str = "VLIE_TEST_EMPTY_PATH_DIR";
        if let Some(dir) = std::env::var_os(PROBE) {
            let dir = Path::new(&dir);
            let program = dir.join("program");
            let copy = dir.join("copy");
            write_executable(&program, "#!/bin/sh\necho ran\n").expect("written");
            copy_executable(&program, &copy).expect("copied");
            assert_eq!(output(&copy), "ran\n");
            return;
        }
        let dir = tempfile::tempdir().expect("a directory");
        let status = Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "programs::unix_programs::a_program_is_written_and_copied_with_an_empty_path",
            ])
            .env(PROBE, dir.path())
            .env("PATH", "")
            .status()
            .expect("the probe runs");
        assert!(status.success());
        assert!(dir.path().join("copy").exists(), "the probe did not run");
    }
}
