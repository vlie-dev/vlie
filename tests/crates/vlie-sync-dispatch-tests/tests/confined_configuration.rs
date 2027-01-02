// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configuration, formatter, model and record reads in a confined worker,
//! where a link or a FIFO takes a file's place between its lookup and its
//! open.

use vlie_test_support as _;

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use vlie_sync_dispatch::config::{ConfigError, find_config_file, load};
    use vlie_sync_dispatch::format::{FormatConfigs, editorconfig_properties};
    use vlie_sync_dispatch::sync::capture::load_captured;
    use vlie_sync_dispatch::{
        BuildInput, ConventionModule, SyncOptions, TrustPolicy, discover_git_dirs,
        enclosing_workspace, hash_build_input, is_workspace_trusted_in, jdk_identity,
        list_trusted_workspaces_in, load_project_config, revoke_workspace_in, sync_gradle,
        trust_workspace_in,
    };

    const CONFIG: &str = "[format]\nindent_width = 2\n";
    const MODEL: &str = r#"{"version": 4, "modules": []}"#;
    const GRADLE: &str = "sourceCompatibility = '8'\n";

    /// What each reader makes of the workspace at `root`, by its name.
    fn read_all(root: &Path) -> Vec<(&'static str, bool)> {
        let source = root.join("src/A.java");
        vec![
            (".vlie.toml", load(&root.join(".vlie.toml")).is_ok()),
            (
                ".editorconfig",
                editorconfig_properties(&source).get("tab_width") == Some("3"),
            ),
            (
                "build.gradle",
                ConventionModule::from_source(
                    &vlie_project_model::discovery::DiskWorkspaceSource,
                    root,
                )
                .java_version
                .is_some(),
            ),
            (
                ".vlie/project.json",
                matches!(load_project_config(root), Ok(Some(_))),
            ),
            (".vlie/captured.json", load_captured(root).is_some()),
        ]
    }

    fn write_all(root: &Path) {
        fs::create_dir_all(root.join(".vlie")).expect("create fixture model directory");
        fs::create_dir_all(root.join("src")).expect("create fixture source directory");
        for (name, text) in [
            (".vlie.toml", CONFIG),
            (".editorconfig", "[*.java]\ntab_width = 3\n"),
            ("build.gradle", GRADLE),
            (".vlie/project.json", MODEL),
            (
                ".vlie/captured.json",
                r#"{"version": 1, "compilations": []}"#,
            ),
        ] {
            fs::write(root.join(name), text)
                .unwrap_or_else(|error| panic!("write fixture input {name}: {error}"));
        }
    }

    fn make_fifo(path: &Path) {
        let made = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("run mkfifo for the replacement fixture");
        assert!(made.success(), "mkfifo {path:?} failed: {made}");
    }

    /// Replace each file of `root` in turn with what `replace` puts there, and
    /// check that its reader alone refuses it, without waiting for a writer.
    fn each_replacement_is_refused(root: &Path, replace: impl Fn(&Path, &Path)) {
        let all = read_all(root);
        assert!(all.iter().all(|(_, read)| *read), "{all:?}");
        for (name, _) in all {
            let path = root.join(name);
            let aside = root.join("aside");
            fs::rename(&path, &aside).expect("move the original fixture input aside");
            replace(&path, &aside);
            for (other, read) in read_all(root) {
                assert_eq!(read, other != name, "{other} with {name} replaced");
            }
            fs::remove_file(&path).expect("remove the replacement fixture input");
            fs::rename(&aside, &path).expect("restore the original fixture input");
        }
    }

    /// REQ-6222: the open handle decides what is read, so a file that a lookup
    /// found and a link or a FIFO then replaced is refused.
    #[test]
    fn a_link_or_fifo_that_replaces_a_found_file_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let outer = directory.path().canonicalize().unwrap();
        let root = outer.join("workspace");
        write_all(&root);
        fs::write(outer.join(".vlie.toml"), CONFIG).unwrap();
        fs::write(outer.join("pom.xml"), "<project/>").unwrap();

        let trust = outer.join("trust.toml");
        let lock = outer.join("trust.lock");
        let aside = outer.join("aside");
        trust_workspace_in(&root, Some(&outer)).unwrap();
        assert!(is_workspace_trusted_in(&root, Some(&outer)));
        fs::rename(&trust, &aside).unwrap();
        make_fifo(&trust);
        assert!(list_trusted_workspaces_in(Some(&outer)).is_err());
        assert!(!is_workspace_trusted_in(&root, Some(&outer)));
        fs::remove_file(&trust).unwrap();
        symlink(&aside, &trust).unwrap();
        assert!(list_trusted_workspaces_in(Some(&outer)).is_err());
        fs::remove_file(&trust).unwrap();
        fs::rename(&aside, &trust).unwrap();
        fs::remove_file(&lock).unwrap();
        make_fifo(&lock);
        assert!(trust_workspace_in(&root, Some(&outer)).is_err());
        fs::remove_file(&lock).unwrap();
        let original_trust = fs::read(&trust).unwrap();

        // A standalone process follows a link and refuses a FIFO.
        each_replacement_is_refused(&root, |path, _| make_fifo(path));

        // The filesystem policy is process-local, so this test has its own
        // integration binary.
        vlie_runtime::filesystem::install(root.clone(), vec![]).unwrap();
        assert!(!is_workspace_trusted_in(&root, Some(&outer)));
        assert!(list_trusted_workspaces_in(Some(&outer)).is_err());
        assert!(trust_workspace_in(&root, Some(&outer)).is_err());
        assert!(revoke_workspace_in(&root, Some(&outer)).is_err());
        assert_eq!(fs::read(&trust).unwrap(), original_trust);
        assert!(!lock.exists());
        let options = SyncOptions::new(root.clone()).with_trust_policy(TrustPolicy::ClientTrusted);
        assert!(sync_gradle(&root, &options).unwrap_err().is_untrusted());
        assert!(!root.join(".vlie/sync.lock").exists());
        each_replacement_is_refused(&root, |path, _| make_fifo(path));
        each_replacement_is_refused(&root, |path, aside| symlink(aside, path).unwrap());

        let git = root.join(".git");
        let git_aside = root.join("git-aside");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert!(discover_git_dirs(&root).is_some());
        fs::rename(&git, &git_aside).unwrap();
        make_fifo(&git);
        assert!(discover_git_dirs(&root).is_none());
        fs::remove_file(&git).unwrap();
        symlink(&git_aside, &git).unwrap();
        assert!(discover_git_dirs(&root).is_none());

        let home = root.join("jdk");
        fs::create_dir(&home).unwrap();
        let release = home.join("release");
        fs::write(&release, "JAVA_VERSION=\"21.0.2\"\n").unwrap();
        assert_eq!(jdk_identity(&home).0, Some(21));
        fs::rename(&release, home.join("saved-release")).unwrap();
        make_fifo(&release);
        assert_eq!(jdk_identity(&home), (None, None));
        fs::remove_file(&release).unwrap();
        symlink(home.join("saved-release"), &release).unwrap();
        assert_eq!(jdk_identity(&home), (None, None));

        // The path that discovery returned is authorized again by its open.
        let config = root.join(".vlie.toml");
        let found = find_config_file(&root.join("src")).unwrap();
        assert_eq!(found, config);
        let formats = FormatConfigs::default();
        let source = root.join("src/A.java");
        assert!(formats.section_for(&source).is_ok());
        fs::remove_file(&config).unwrap();
        make_fifo(&config);
        assert!(matches!(load(&found), Err(ConfigError::Io { .. })));
        fs::remove_file(&config).unwrap();
        symlink(outer.join(".vlie.toml"), &config).unwrap();
        assert!(matches!(load(&found), Err(ConfigError::Io { .. })));
        // Neither the link nor the file above the root is found any more.
        assert_eq!(find_config_file(&root.join("src")), None);
        assert_eq!(*formats.section_for(&source).unwrap(), Default::default());

        // An upward search ends at the root, whatever lies above it.
        assert_eq!(enclosing_workspace(&root.join("src")), Some(root.clone()));
        assert_eq!(enclosing_workspace(&outer), None);
        // A build input outside the grants is never read.
        assert_eq!(
            hash_build_input(&outer.join("pom.xml")),
            BuildInput::Unreadable
        );
        assert_eq!(hash_build_input(&outer), BuildInput::Unreadable);
        assert!(matches!(
            hash_build_input(&root.join("build.gradle")),
            BuildInput::Regular(_)
        ));
        let missing: PathBuf = root.join("absent/pom.xml");
        assert_eq!(hash_build_input(&missing), BuildInput::Missing);
    }
}
