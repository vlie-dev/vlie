// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};

    use vlie_sync_core::{SyncEnvironment, process::*};
    use vlie_sync_inputs::hashes::BuildDiscoverySource;
    use vlie_test_mocks::cache_directories::MemoryCacheDirectories;

    const ROOT: &str = "/virtual/build";
    const HOME: &str = "/virtual/home";
    const CACHE: &str = "/virtual/cache";
    const TEMP: &str = "/virtual/temp";

    fn source() -> MemoryCacheDirectories {
        let mut source = MemoryCacheDirectories::new(ROOT, [CACHE.into(), TEMP.into()]);
        source.files.directory(HOME);
        source
    }

    fn environment(vars: &[(&str, &str)]) -> SyncEnvironment {
        [("HOME", HOME), ("USERPROFILE", HOME)]
            .into_iter()
            .chain(vars.iter().copied())
            .collect()
    }

    fn empty_environment() -> SyncEnvironment {
        std::iter::empty::<(&str, &str)>().collect()
    }

    fn gradle_fallback() -> PathBuf {
        Path::new(CACHE).join("gradle")
    }
    fn maven_fallback() -> PathBuf {
        Path::new(CACHE).join("m2/repository")
    }

    #[test]
    fn gradle_fallback_respects_explicit_env_and_writable_default() {
        let mut source = source();
        assert_eq!(
            fallback_gradle_user_home_from(
                &source,
                &environment(&[("GRADLE_USER_HOME", "/custom/gradle")])
            ),
            None
        );
        assert!(source.probes.borrow().is_empty());
        assert_eq!(
            fallback_gradle_user_home_from(&source, &empty_environment()),
            Some(gradle_fallback())
        );
        assert_eq!(
            fallback_gradle_user_home_from(&source, &environment(&[("GRADLE_USER_HOME", "")])),
            None
        );
        assert!(!source.files.is_directory(&Path::new(HOME).join(".gradle")));
        source
            .files
            .file(Path::new(HOME).join(".gradle/caches"), "");
        assert_eq!(
            fallback_gradle_user_home_from(&source, &environment(&[])),
            Some(gradle_fallback())
        );
    }

    #[test]
    fn maven_fallback_respects_env_settings_and_unwritable_repo() {
        let mut source = source();
        let root = Path::new(ROOT);
        assert_eq!(
            fallback_maven_local_repo_from(
                &source,
                &environment(&[("MAVEN_OPTS", "-Dmaven.repo.local=custom")]),
                root
            ),
            None
        );
        assert!(source.probes.borrow().is_empty());
        assert_eq!(
            fallback_maven_local_repo_from(&source, &empty_environment(), root),
            Some(maven_fallback())
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            None
        );
        assert!(!source.files.is_directory(&Path::new(HOME).join(".m2")));
        let user = Path::new(HOME).join(".m2/settings.xml");
        source
            .files
            .file(Path::new(HOME).join(".m2/repository/.locks"), "");
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            Some(maven_fallback())
        );
        source.files.file(
            &user,
            "<settings><localRepository>/virtual/home/custom-repo</localRepository></settings>",
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            None
        );
        source.files.file(
            &user,
            "<settings><localRepository>${user.home}/custom-repo</localRepository></settings>",
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            None
        );
        source.files.file(
            &user,
            "<settings><localRepository>${env.M2_REPO}</localRepository></settings>",
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            None
        );
    }

    /// The named user settings decide the repository in place of the default.
    #[test]
    fn the_named_user_settings_decide_the_local_repository() {
        let mut source = source();
        let root = Path::new(ROOT);
        source
            .files
            .file(Path::new(HOME).join(".m2/repository"), "");
        source.files.file(
            root.join("team settings.xml"),
            "<settings><localRepository>team-repository</localRepository></settings>",
        );
        assert_eq!(
            fallback_maven_local_repo_from(
                &source,
                &environment(&[("MAVEN_ARGS", "-s 'team settings.xml'")]),
                root
            ),
            None
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), root),
            Some(maven_fallback())
        );
    }

    #[test]
    fn maven_fallback_leaves_the_repository_the_project_names() {
        let mut source = source();
        let root = Path::new(ROOT);
        let module = root.join("services/app");
        source.files.directory(&module);
        source
            .files
            .file(Path::new(HOME).join(".m2/repository"), "");
        let settings = root.join(".mvn");
        source.files.file(settings.join("maven.config"), "-T1C\n");
        let env = environment(&[]);
        assert_eq!(
            fallback_maven_local_repo_from(&source, &env, root),
            Some(maven_fallback())
        );
        for name in ["maven.config", "jvm.config"] {
            let file = settings.join(name);
            source.files.file(&file, "-Dmaven.repo.local=.repo\n");
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, root),
                None,
                "{name}"
            );
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, &module),
                None,
                "{name}"
            );
            source.files.file(&file, "");
        }
        for text in [
            "# -Dmaven.repo.local=.repo\n",
            "-Dmaven.repo.local.tail=/shared\n",
            "maven.repo.local=goal",
        ] {
            source.files.file(settings.join("maven.config"), text);
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, root),
                Some(maven_fallback()),
                "{text}"
            );
        }
        for text in [
            "-D maven.repo.local=.repo",
            "--define maven.repo.local=.repo",
            "--define=maven.repo.local=.repo",
        ] {
            source.files.file(settings.join("maven.config"), text);
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, root),
                None,
                "{text}"
            );
        }
        source
            .files
            .file(settings.join("maven.config"), "-Dmaven.repo.local=.repo\n");
        source.files.directory(module.join(".mvn"));
        assert_eq!(
            fallback_maven_local_repo_from(&source, &env, &module),
            Some(maven_fallback())
        );
    }

    #[test]
    fn maven_fallback_reads_the_settings_the_project_names() {
        let mut source = source();
        let root = Path::new(ROOT);
        source
            .files
            .file(Path::new(HOME).join(".m2/repository"), "");
        source.files.file(
            root.join("ci.xml"),
            "<settings><localRepository><!-- ci -->.repo</localRepository></settings>",
        );
        source.files.file(
            root.join("computed.xml"),
            "<settings><localRepository>${env.CI_REPO}</localRepository></settings>",
        );
        source.files.file(
            root.join("blocked.xml"),
            "<settings><localRepository>ci.xml</localRepository></settings>",
        );
        source.files.file(root.join("plain.xml"), "<settings/>");
        let env = environment(&[]);
        for options in [
            "-s\nci.xml\n",
            "--settings=ci.xml\n",
            "-gs ci.xml\n",
            "-s plain.xml -gs ci.xml\n",
            "-s computed.xml\n",
            "-s ${ci.settings}\n",
        ] {
            source.files.file(root.join(".mvn/maven.config"), options);
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, root),
                None,
                "{options}"
            );
        }
        for options in [
            "-T1C\n",
            "# -s ci.xml\n",
            "--settings=\n",
            "-s plain.xml\n",
            "-s blocked.xml -gs ci.xml\n",
        ] {
            source.files.file(root.join(".mvn/maven.config"), options);
            assert_eq!(
                fallback_maven_local_repo_from(&source, &env, root),
                Some(maven_fallback()),
                "{options}"
            );
        }
    }

    /// The actual adapter resolves a project root relative to the process cwd.
    #[test]
    fn maven_fallback_finds_the_project_from_a_relative_root() {
        let current = std::env::current_dir().unwrap();
        let project = tempfile::tempdir_in(&current).unwrap();
        let module = project.path().join("app");
        std::fs::create_dir_all(project.path().join(".mvn")).unwrap();
        std::fs::create_dir(&module).unwrap();
        std::fs::write(
            project.path().join(".mvn/jvm.config"),
            "-Xmx1g -Dmaven.repo.local=.repo\n",
        )
        .unwrap();
        let relative = module.strip_prefix(&current).unwrap().join("../app");
        assert!(relative.is_relative());
        assert_eq!(
            fallback_maven_local_repo(&empty_environment(), &relative),
            None
        );
    }

    #[test]
    fn readonly_tool_homes_trigger_fallback_for_non_root_users() {
        let mut source = source();
        let home = Path::new(HOME);
        source.files.directory(home.join(".gradle"));
        source.files.directory(home.join(".m2"));
        source.deny_write(home.join(".gradle"));
        source.deny_write(home.join(".m2"));
        assert_eq!(
            fallback_gradle_user_home_from(&source, &environment(&[])),
            Some(gradle_fallback())
        );
        assert_eq!(
            fallback_maven_local_repo_from(&source, &environment(&[]), Path::new(ROOT)),
            Some(maven_fallback())
        );
    }

    #[test]
    fn cache_fallback_tries_creation_and_write_probe_in_precedence_order() {
        let mut source = source();
        let cache = gradle_fallback();
        let temp = Path::new(TEMP).join("gradle");
        source.deny_creation(&cache);
        assert_eq!(
            fallback_gradle_user_home_from(&source, &empty_environment()),
            Some(temp.clone())
        );
        assert_eq!(*source.creations.borrow(), [cache.clone(), temp.clone()]);
        assert_eq!(*source.probes.borrow(), std::slice::from_ref(&temp));
        let mut source = self::source();
        source.deny_write(&cache);
        source.deny_write(&temp);
        assert_eq!(
            fallback_gradle_user_home_from(&source, &empty_environment()),
            None
        );
        assert_eq!(*source.creations.borrow(), [cache.clone(), temp.clone()]);
        assert_eq!(*source.probes.borrow(), [cache, temp]);
    }

    #[test]
    fn cache_probe_never_uses_a_broken_link_or_non_directory_ancestor() {
        let mut source = source();
        let home = Path::new(HOME);
        let gradle = home.join(".gradle");
        source.files.directory(&gradle);
        source.files.link(gradle.join("native"), "/virtual/missing");
        assert_eq!(
            fallback_gradle_user_home_from(&source, &environment(&[])),
            Some(gradle_fallback())
        );
        source.files.directory(home.join("readonly"));
        source.deny_entry(home.join("readonly"), std::io::ErrorKind::PermissionDenied);
        assert!(!dir_is_writable_from(&source, &home.join("readonly/sub")));
        source.files.file(home.join("file"), "");
        assert!(!dir_is_writable_from(&source, &home.join("file/sub")));
        assert!(dir_is_writable_from(&source, &home.join("missing/sub")));
        assert!(source.probes.borrow().contains(&home.to_path_buf()));
    }

    #[test]
    fn disk_cache_probe_leaves_missing_directories_and_no_probe_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing/deeper");
        assert!(dir_is_writable_from(&DiskCacheDirectorySource, &missing));
        assert!(!dir.path().join("missing").exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let blocking = dir.path().join("file");
        std::fs::write(&blocking, "").unwrap();
        assert!(!dir_is_writable_from(&DiskCacheDirectorySource, &blocking));
        assert!(!dir_is_writable_from(
            &DiskCacheDirectorySource,
            &blocking.join("child")
        ));
    }
}
