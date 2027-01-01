// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::path::PathBuf;

    use std::process::Command;
    use vlie_xtask_verify::verify::changes::{changed_files, parse_porcelain_paths, rust_diff};

    /// A throwaway repository, isolated from the developer's git settings.
    struct Repo {
        path: PathBuf,
    }

    impl Repo {
        fn new(name: &str, branch: &str) -> Repo {
            let path =
                std::env::temp_dir().join(format!("vlie-verify-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            let repo = Repo { path };
            repo.git(&["init", "-q", "-b", branch]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .args([
                    "-c",
                    "user.name=Vlie",
                    "-c",
                    "user.email=vlie@example.invalid",
                ])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                // Git also accepts configuration inherited from its caller.
                // Synthetic commits must not depend on the caller's signing key.
                .env_remove("GIT_CONFIG_COUNT")
                .env_remove("GIT_CONFIG_PARAMETERS")
                .current_dir(&self.path)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        }

        /// Commit a new file named `name` and return the commit.
        fn commit(&self, name: &str) -> String {
            std::fs::write(self.path.join(name), name).unwrap();
            self.git(&["add", name]);
            self.git(&["commit", "-q", "-m", name]);
            self.git(&["rev-parse", "HEAD"])
        }

        fn changed(&self, base: Option<&str>) -> (Vec<String>, bool) {
            changed_files(&self.path, base).unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn a_stale_local_main_does_not_count_work_merged_since() {
        let repo = Repo::new("stale-main", "main");
        let old = repo.commit("old.txt");
        let merged = repo.commit("merged.txt");
        repo.git(&["update-ref", "refs/remotes/origin/main", &merged]);
        repo.git(&["checkout", "-q", "-b", "topic"]);
        repo.git(&["branch", "-f", "main", &old]);
        repo.commit("topic.txt");

        assert_eq!(repo.changed(None), (vec!["topic.txt".to_owned()], true));
        assert_eq!(
            repo.changed(Some("main")),
            (vec!["merged.txt".to_owned(), "topic.txt".to_owned()], true),
            "an explicit base is taken as given"
        );
    }

    #[test]
    fn a_local_main_ahead_of_its_remote_wins() {
        let repo = Repo::new("main-ahead", "main");
        let pushed = repo.commit("pushed.txt");
        repo.git(&["update-ref", "refs/remotes/origin/main", &pushed]);
        repo.commit("local.txt");
        repo.git(&["checkout", "-q", "-b", "topic"]);
        repo.commit("topic.txt");

        assert_eq!(repo.changed(None), (vec!["topic.txt".to_owned()], true));
    }

    #[test]
    fn fixture_repositories_ignore_inherited_git_configuration() {
        // Run a commit-building regression in a child so injecting Git
        // configuration cannot affect other tests running in this process.
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verify::changes::tests::a_local_main_ahead_of_its_remote_wins",
            ])
            .env("GIT_CONFIG_COUNT", "3")
            .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
            .env("GIT_CONFIG_VALUE_0", "true")
            .env("GIT_CONFIG_KEY_1", "gpg.format")
            .env("GIT_CONFIG_VALUE_1", "ssh")
            .env("GIT_CONFIG_KEY_2", "user.signingkey")
            .env("GIT_CONFIG_VALUE_2", "missing-fixture-signing-key")
            .env(
                "GIT_CONFIG_PARAMETERS",
                "'commit.gpgsign'='true' 'gpg.format'='ssh' 'user.signingkey'='missing-fixture-signing-key'",
            )
            .output()
            .unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "fixture test with inherited signing configuration: {out:?}"
        );
    }

    /// The words of the diff pick the fixtures of the diagnostics it names,
    /// and new code is the likeliest to name one.
    #[test]
    fn the_diff_holds_the_lines_of_a_new_untracked_file() {
        let repo = Repo::new("untracked", "main");
        let base = repo.commit("lib.rs");
        std::fs::write(repo.path.join("new rule.rs"), "a\nArrayRequired\n").unwrap();
        std::fs::write(repo.path.join("notes.txt"), "K17001\n").unwrap();
        for since in [None, Some(base.as_str())] {
            let diff = rust_diff(&repo.path, since);
            assert!(diff.lines().any(|line| line == "+ArrayRequired"), "{diff}");
            assert!(!diff.contains("K17001"), "{diff}");
        }
    }

    #[test]
    fn without_a_main_line_every_check_runs() {
        let repo = Repo::new("no-main", "trunk");
        repo.commit("only.txt");
        std::fs::write(repo.path.join("new.txt"), "new").unwrap();

        assert_eq!(repo.changed(None), (vec!["new.txt".to_owned()], false));
        assert!(
            changed_files(&repo.path, Some("main")).is_err(),
            "an explicit base that does not resolve is an error"
        );
    }

    #[test]
    fn parses_git_porcelain_including_renames() {
        let sample = " M crates/syntax/vlie-parse-queries/src/lib.rs\0R  crates/tools/vlie-xtask/src/new.rs\0old.rs\0?? a -> README.md\0";
        assert_eq!(
            parse_porcelain_paths(sample),
            vec![
                "crates/syntax/vlie-parse-queries/src/lib.rs".to_owned(),
                "crates/tools/vlie-xtask/src/new.rs".to_owned(),
                "old.rs".to_owned(),
                "a -> README.md".to_owned(),
            ]
        );
    }
}
