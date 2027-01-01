// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reads and writes of a confined worker's commands refuse a path that
//! was replaced after its name was looked up. A separate binary because
//! installing the worker's filesystem scope is process-wide.

use vlie_test_support as _;

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use vlie_runtime::filesystem;
    use vlied_output::output::write_report;
    use vlied_script_commands::read_overlays;
    use vlied_script_commands::script::read_script_file;
    use vlied_format::{FmtOptions, run_fmt};

    const UNFORMATTED: &str = "class A{}";

    fn fifo(path: &Path) {
        let made = Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("run mkfifo for the replacement fixture");
        assert!(made.success(), "mkfifo {path:?} failed: {made}");
    }

    fn overlay(root: &Path, input: &str) -> std::io::Result<usize> {
        let arguments = [(PathBuf::from("New.java"), PathBuf::from(input))];
        read_overlays(root, root, &arguments, std::io::empty()).map(|read| read.len())
    }

    fn script(root: &Path, path: &Path) -> String {
        match read_script_file(root, path, root) {
            Ok(_) => "read".to_owned(),
            Err(refusal) => refusal,
        }
    }

    fn format(path: &Path) -> bool {
        let options = FmtOptions {
            paths: vec![path.to_path_buf()],
            ..FmtOptions::default()
        };
        run_fmt(&options, std::io::empty()).is_ok()
    }

    #[test]
    fn confined_commands_refuse_replaced_paths() {
        let workspace = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let root = workspace.path().canonicalize().unwrap();
        let outside = outside_dir.path().canonicalize().unwrap();
        filesystem::install(root.clone(), vec![]).unwrap();

        let parent = root.join("sub");
        fs::create_dir(&parent).unwrap();
        for directory in [&parent, &outside] {
            fs::write(directory.join("input"), UNFORMATTED).unwrap();
            fs::write(directory.join("A.java"), UNFORMATTED).unwrap();
            fs::write(directory.join("report"), "old").unwrap();
        }
        for directory in [&parent, &outside] {
            fs::write(directory.join("run.star"), "1\n").unwrap();
        }
        let source = parent.join("A.java");
        let starlark = parent.join("run.star");
        let report = parent.join("report");

        // The regular files are read and written.
        assert_eq!(overlay(&root, "sub/input").unwrap(), 1);
        write_report(&report, "new").unwrap();
        assert_eq!(fs::read_to_string(&report).unwrap(), "new");
        assert!(format(&source));
        assert_ne!(fs::read_to_string(&source).unwrap(), UNFORMATTED);
        assert!(format(&parent));
        assert!(format(&parent.join("*.java")));
        filesystem::rewrite_workspace_file(&source, b"class A {}\n").unwrap();
        assert!(script(&root, &starlark).contains("isn't trusted"));

        // A file replaced by a FIFO is refused without waiting for a peer.
        for path in [
            parent.join("input"),
            source.clone(),
            report.clone(),
            starlark.clone(),
        ] {
            fs::remove_file(&path).unwrap();
            fifo(&path);
        }
        assert!(overlay(&root, "sub/input").is_err());
        assert!(write_report(&report, "newer").is_err());
        assert!(!format(&source));
        assert!(filesystem::rewrite_workspace_file(&source, b"new").is_err());
        assert!(script(&root, &starlark).contains("can't read the script"));

        // A file replaced by a link is refused, and its target keeps its text.
        for name in ["input", "A.java", "report", "run.star"] {
            let path = parent.join(name);
            fs::remove_file(&path).unwrap();
            symlink(outside.join(name), &path).unwrap();
        }
        assert!(overlay(&root, "sub/input").is_err());
        assert!(write_report(&report, "newer").is_err());
        assert!(!format(&source));
        assert!(filesystem::rewrite_workspace_file(&source, b"new").is_err());
        assert!(script(&root, &starlark).contains("can't read the script"));

        // So is a parent component replaced by a link.
        fs::remove_dir_all(&parent).unwrap();
        symlink(&outside, &parent).unwrap();
        assert!(overlay(&root, "sub/input").is_err());
        assert!(write_report(&report, "newer").is_err());
        assert!(write_report(&parent.join("new"), "newer").is_err());
        assert!(!format(&source));
        assert!(filesystem::rewrite_workspace_file(&source, b"new").is_err());
        assert!(script(&root, &starlark).contains("can't read the script"));
        // A directory or glob operand through the link names nothing.
        assert!(!format(&parent));
        assert!(!format(&parent.join("*.java")));

        assert_eq!(
            fs::read_to_string(outside.join("A.java")).unwrap(),
            UNFORMATTED
        );
        assert_eq!(fs::read_to_string(outside.join("report")).unwrap(), "old");
        assert!(!outside.join("new").exists());
    }
}
