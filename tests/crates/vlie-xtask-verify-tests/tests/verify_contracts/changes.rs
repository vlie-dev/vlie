// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::io;
    use std::path::Path;
    use std::process::Output;

    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
    use vlie_xtask_verify::verify::changes::{
        changed_files_with, parse_porcelain_paths, rust_diff_with,
    };

    fn ok(text: &str) -> io::Result<Output> {
        Ok(Output {
            status: exit_status(0),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }

    fn failed(message: &str) -> io::Result<Output> {
        Ok(Output {
            status: exit_status(1),
            stdout: Vec::new(),
            stderr: message.as_bytes().to_vec(),
        })
    }

    fn ask(
        script: &mut ScriptedCalls<Vec<String>, io::Result<Output>>,
        args: &[&str],
    ) -> io::Result<Output> {
        script
            .call(args.iter().map(|arg| (*arg).to_owned()).collect())
            .unwrap()
    }

    #[test]
    fn a_stale_local_main_does_not_count_work_merged_since() {
        let mut script = ScriptedCalls::new([
            ok(""),
            ok("old\n"),
            ok("merged\n"),
            ok(""),
            ok("topic.txt\0"),
        ]);
        assert_eq!(
            changed_files_with(None, |args| ask(&mut script, args)).unwrap(),
            (vec!["topic.txt".to_owned()], true)
        );
        assert_eq!(
            script.calls(),
            [
                vec!["status", "--porcelain=v1", "-z", "-uall"],
                vec!["merge-base", "main", "HEAD"],
                vec!["merge-base", "origin/main", "HEAD"],
                vec!["merge-base", "--is-ancestor", "old", "merged"],
                vec![
                    "diff",
                    "--name-only",
                    "--no-renames",
                    "-z",
                    "merged...HEAD",
                    "--"
                ],
            ]
        );
        let mut explicit = ScriptedCalls::new([ok(""), ok("merged.txt\0topic.txt\0")]);
        assert_eq!(
            changed_files_with(Some("main"), |args| ask(&mut explicit, args)).unwrap(),
            (vec!["merged.txt".to_owned(), "topic.txt".to_owned()], true)
        );
        assert_eq!(
            explicit.calls()[1],
            [
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                "main...HEAD",
                "--"
            ]
        );
    }

    #[test]
    fn a_local_main_ahead_of_its_remote_wins() {
        let mut script = ScriptedCalls::new([
            ok(""),
            ok("local\n"),
            ok("pushed\n"),
            failed("not ancestor"),
            ok("topic.txt\0"),
        ]);
        assert_eq!(
            changed_files_with(None, |args| ask(&mut script, args)).unwrap(),
            (vec!["topic.txt".to_owned()], true)
        );
        assert_eq!(
            script.calls()[4],
            [
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                "local...HEAD",
                "--"
            ]
        );
    }

    #[test]
    fn the_diff_holds_the_lines_of_a_new_untracked_file() {
        let mut fs = MemoryFileSystem::default();
        fs.put_file("repo/ new rule.rs", b"a\nArrayRequired\n");
        fs.put_file("repo/notes.txt", b"K17001\n");
        for since in [None, Some("base")] {
            let mut replies = vec![ok("base\n")];
            if since.is_none() {
                replies.push(failed("no remote branch"));
            }
            replies.extend([ok("+tracked\n"), ok(" new rule.rs\0gone.rs\0")]);
            let mut script = ScriptedCalls::new(replies);
            let diff = rust_diff_with(Path::new("repo"), since, &fs, |args| ask(&mut script, args));
            assert!(diff.lines().any(|line| line == "+ArrayRequired"), "{diff}");
            assert!(!diff.contains("K17001"), "{diff}");
            assert_eq!(
                script.calls().last().unwrap(),
                &[
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                    "-z",
                    "--",
                    "*.rs"
                ]
            );
        }
    }

    #[test]
    fn without_a_main_line_every_check_runs() {
        let mut script = ScriptedCalls::new([
            ok("?? new.txt\0"),
            failed("main is absent"),
            failed("remote is absent"),
        ]);
        assert_eq!(
            changed_files_with(None, |args| ask(&mut script, args)).unwrap(),
            (vec!["new.txt".to_owned()], false)
        );
        let mut explicit = ScriptedCalls::new([ok("?? new.txt\0"), failed("unknown ref")]);
        assert!(
            changed_files_with(Some("main"), |args| ask(&mut explicit, args))
                .unwrap_err()
                .to_string()
                .contains("cannot compare main with HEAD: unknown ref")
        );
    }

    #[test]
    fn parses_git_porcelain_including_renames() {
        let sample = " M crates/syntax/vlie-parse-queries/src/lib.rs\0R  crates/tools/vlie-xtask/src/new.rs\0old.rs\0?? a -> README.md\0C  another\0original\0";
        assert_eq!(
            parse_porcelain_paths(sample),
            [
                "crates/syntax/vlie-parse-queries/src/lib.rs",
                "crates/tools/vlie-xtask/src/new.rs",
                "old.rs",
                "a -> README.md",
                "another",
                "original"
            ]
        );
        assert!(parse_porcelain_paths("?? \0x\0").is_empty());
    }

    #[test]
    fn unavailable_git_or_invalid_path_text_selects_everything() {
        let malformed = Ok(Output {
            status: exit_status(0),
            stdout: b"?? \xff\0".to_vec(),
            stderr: vec![],
        });
        for reply in [
            failed("not a repository"),
            Err(io::Error::other("git unavailable")),
            malformed,
        ] {
            let mut script = ScriptedCalls::new([reply]);
            assert_eq!(
                changed_files_with(None, |args| ask(&mut script, args)).unwrap(),
                (vec![], false)
            );
            assert_eq!(script.calls().len(), 1);
        }
    }

    #[test]
    fn one_main_line_and_worktree_changes_are_combined_and_deduplicated() {
        let mut script = ScriptedCalls::new([
            ok(" M tracked\0?? new\0"),
            failed("no local main"),
            ok("remote\n"),
            ok("tracked\0committed\0"),
        ]);
        assert_eq!(
            changed_files_with(None, |args| ask(&mut script, args)).unwrap(),
            (
                vec![
                    "committed".to_owned(),
                    "new".to_owned(),
                    "tracked".to_owned()
                ],
                true
            )
        );
        let mut failed_diff = ScriptedCalls::new([
            ok("?? new\0"),
            failed("no local main"),
            ok("remote\n"),
            failed("incomplete git data"),
        ]);
        assert_eq!(
            changed_files_with(None, |args| ask(&mut failed_diff, args)).unwrap(),
            (vec!["new".to_owned()], false)
        );
    }

    #[test]
    fn no_merge_base_yields_no_rust_diff_and_no_untracked_read() {
        let mut script = ScriptedCalls::new([failed("unknown base")]);
        assert_eq!(
            rust_diff_with(
                Path::new("repo"),
                Some("unknown"),
                &MemoryFileSystem::default(),
                |args| ask(&mut script, args)
            ),
            ""
        );
    }
}
