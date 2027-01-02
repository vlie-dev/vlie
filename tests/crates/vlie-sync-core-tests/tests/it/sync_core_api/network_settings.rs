// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::Path;
    use vlie_sync_core::network::*;
    use vlie_sync_core::{BuildTool, SyncEnvironment};
    use vlie_sync_inputs::hashes::DiskBuildDiscoverySource;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn environment(variables: &[(&str, &str)]) -> SyncEnvironment {
        variables.iter().copied().collect()
    }

    fn proxy(tool: BuildTool, environment: &SyncEnvironment, root: &Path) -> (String, String) {
        let proxy = tool_proxy(tool, environment, root).expect("a proxy");
        (proxy.address, proxy.source)
    }

    /// REQ-1140: a user `gradle.properties` that sets no proxy doesn't hide
    /// the project's, and each name comes from the strongest layer with it.
    #[test]
    fn gradle_layers_merge_by_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let user = dir.path().join("home/.gradle/gradle.properties");
        write(&user, "repoUser=me\n");
        write(
            &root.join("gradle.properties"),
            "systemProp.https.proxyHost = project-proxy\nsystemProp.https.proxyPort:2\n",
        );
        let environment = environment(&[
            ("HOME", dir.path().join("home").to_str().unwrap()),
            ("GRADLE_OPTS", "\"-Dhttps.proxyHost=option-proxy\" -Xmx1g"),
            ("HTTPS_PROXY", "http://u:p@env-proxy:3/"),
        ]);
        let project = root.join("gradle.properties").display().to_string();
        assert_eq!(
            proxy(BuildTool::Gradle, &environment, &root),
            ("project-proxy:2".into(), project)
        );
        assert_eq!(
            settings_file(BuildTool::Gradle, &environment, &root),
            Some(user.clone())
        );
        write(&user, "systemProp.https.proxyHost=user-proxy\n");
        assert_eq!(
            proxy(BuildTool::Gradle, &environment, &root).0,
            "user-proxy:2"
        );
        assert_eq!(
            variable_proxy(&environment).map(|p| p.address).as_deref(),
            Some("env-proxy:3")
        );
    }

    /// A quoted settings path with a space, and the global settings' proxy
    /// when the user's sets none.
    #[test]
    fn maven_arguments_keep_quoted_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let proxy_of = |host: &str| {
            format!(
                "<settings><proxies><proxy><host>{host}</host><port>1</port></proxy></proxies></settings>"
            )
        };
        write(&dir.path().join("my files/user.xml"), "<settings/>");
        write(
            &dir.path().join("maven/conf/settings.xml"),
            &proxy_of("global"),
        );
        let user = dir.path().join("my files/user.xml");
        let args = format!("-B -s \"{}\"", user.display());
        let environment = environment(&[
            ("HOME", dir.path().to_str().unwrap()),
            ("MAVEN_HOME", dir.path().join("maven").to_str().unwrap()),
            ("MAVEN_ARGS", &args),
        ]);
        assert_eq!(
            settings_file(BuildTool::Maven, &environment, &root),
            Some(user.clone())
        );
        assert_eq!(proxy(BuildTool::Maven, &environment, &root).0, "global:1");
        write(&user, &proxy_of("user"));
        assert_eq!(proxy(BuildTool::Maven, &environment, &root).0, "user:1");

        write(
            &root.join(".mvn/maven.config"),
            "-s\nsome dir/a.xml\n--global-settings other dir/b.xml\n-B -q",
        );
        let (_, arguments) = options(BuildTool::Maven, &environment, &root)
            .into_iter()
            .find(|(source, _)| source.ends_with("maven.config"))
            .unwrap();
        assert_eq!(
            arguments,
            [
                "-s",
                "some dir/a.xml",
                "--global-settings",
                "other dir/b.xml",
                "-B",
                "-q"
            ]
        );
    }

    #[test]
    fn properties_read_continuations_and_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.properties");
        write(&path, "a=one\\\n   two\n# c\nb\\:c  d\\ne\nf : \\u0041\n");
        assert_eq!(
            properties(&path),
            [
                ("a".into(), "onetwo".into()),
                ("b:c".into(), "d\ne".into()),
                ("f".into(), "A".into()),
            ]
        );
    }

    #[test]
    fn maven_settings_uses_first_flag_and_variable_proxy_handles_slash_in_password_and_at_in_path()
    {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.xml");
        let second = dir.path().join("second.xml");
        write(&first, "<settings/>");
        write(&second, "<settings/>");
        let args = format!("-s {} -s {}", first.display(), second.display());
        let env = environment(&[
            ("HOME", dir.path().to_str().unwrap()),
            ("MAVEN_ARGS", &args),
            ("HTTPS_PROXY", "http://u:p@proxy.corp:8080/path@with@at"),
        ]);
        assert_eq!(
            settings_file(BuildTool::Maven, &env, dir.path()),
            Some(first)
        );
        assert_eq!(
            variable_proxy(&env).map(|p| p.address),
            Some("proxy.corp:8080".to_owned())
        );

        let slash_pass = environment(&[(
            "HTTPS_PROXY",
            "http://alice:p/ass@proxy.corp:8080/path@with@at",
        )]);
        assert_eq!(
            variable_proxy(&slash_pass).map(|p| p.address),
            Some("proxy.corp:8080".to_owned())
        );
        assert_eq!(
            split_proxy_authority("http://alice:p/ass@proxy.corp:8080/path@with@at"),
            (Some("alice:p/ass"), "proxy.corp:8080")
        );

        // Plain URL property in gradle.properties must NOT be treated as a secret
        // so download reports still name the host (REQ-1140).
        write(
            &dir.path().join("gradle.properties"),
            "repoUrl=https://repo.example/maven\nauthUrl=https://bot:pw123@auth.example/maven\n",
        );
        let found = settings_secrets_from(&DiskBuildDiscoverySource, &env, dir.path(), |_| false);
        assert!(
            !found.iter().any(|s| s.contains("repo.example")),
            "{found:?}"
        );
        assert!(found.iter().any(|s| s == "pw123"), "{found:?}");

        let netrc_dir = tempfile::tempdir().unwrap();
        write(
            &netrc_dir.path().join(".netrc"),
            "machine repo.example login password password \"my secret pass\" account acct1\n",
        );
        let netrc_env: SyncEnvironment = [
            ("HOME", netrc_dir.path()),
            ("USERPROFILE", netrc_dir.path()),
        ]
        .into_iter()
        .collect();
        let secrets = settings_secrets_from(
            &DiskBuildDiscoverySource,
            &netrc_env,
            netrc_dir.path(),
            |_| false,
        );
        assert_eq!(secrets, vec!["my secret pass", "acct1"]);
    }
}

#[test]
fn settings_discovery_uses_the_nearest_maven_options_and_complete_proxy_fields() {
    use std::path::Path;
    use vlie_sync_core::network::*;
    use vlie_sync_core::{BuildTool, SyncEnvironment};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new("/virtual/build/module");
    let base = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let user = root.join("configured user.xml");
    let global = root.join("global config.xml");
    source.file(
        base.join(".mvn/maven.config"),
        "-s\nconfigured user.xml\n--global-settings global config.xml",
    );
    source.file(
        base.join(".mvn/jvm.config"),
        "-Djavax.net.ssl.trustStore=custom.jks",
    );
    source.file("/virtual/.mvn/maven.config", "-s farther.xml");
    source.file(&user, "<settings><proxies><proxy><active>fa<!-- -->lse</active><host>disabled</host></proxy></proxies></settings>");
    source.file(&global, "<settings><proxies><proxy><host>proxy<!-- -->.example</host><port>8<!-- -->080</port></proxy></proxies></settings>");
    let environment: SyncEnvironment = std::iter::empty::<(&str, &str)>().collect();
    assert_eq!(
        settings_layers_from(&source, BuildTool::Maven, &environment, root),
        [user.clone(), global.clone()]
    );
    assert_eq!(
        settings_file_from(&source, BuildTool::Maven, &environment, root),
        Some(user)
    );
    assert_eq!(
        tool_proxy_from(&source, BuildTool::Maven, &environment, root),
        Some(Proxy {
            address: "proxy.example:8080".into(),
            source: global.display().to_string(),
        })
    );
    assert_eq!(
        trust_store_source_from(&source, BuildTool::Maven, &environment, root),
        Some(base.join(".mvn/jvm.config"))
    );
    source.directory(root.join(".mvn"));
    assert!(settings_layers_from(&source, BuildTool::Maven, &environment, root).is_empty());
}

#[test]
fn properties_decode_java_line_endings_and_surrogate_pairs_from_regular_files_only() {
    use std::path::Path;
    use vlie_sync_core::network::{properties, properties_from};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let path = root.join("gradle.properties");
    let text = "a=one\\\r   two\r\nb=three\nc=before\\uD83D\\uDE00after\r";
    source.file(&path, text);
    let expected = vec![
        ("a".into(), "onetwo".into()),
        ("b".into(), "three".into()),
        ("c".into(), "before😀after".into()),
    ];
    assert_eq!(properties_from(&source, &path), expected);
    let disk = tempfile::tempdir().unwrap();
    let disk_path = disk.path().join("gradle.properties");
    std::fs::write(&disk_path, text).unwrap();
    assert_eq!(properties(&disk_path), expected);
    source.file(&path, b"secret=valid-prefix\xff");
    assert!(properties_from(&source, &path).is_empty());
    source.unreadable(&path);
    assert!(properties_from(&source, &path).is_empty());
    source.special(&path);
    assert!(properties_from(&source, &path).is_empty());
}

#[test]
fn a_proxy_path_at_sign_does_not_replace_an_authority_without_userinfo() {
    use vlie_sync_core::network::split_proxy_authority;

    assert_eq!(
        split_proxy_authority("https://repo.example/path@unrelated.example:8080/files"),
        (None, "repo.example")
    );
    assert_eq!(
        split_proxy_authority("https://bot:p/ass@proxy.example:8080/file"),
        (Some("bot:p/ass"), "proxy.example:8080")
    );
}

#[test]
fn maven_settings_internal_entities_supply_proxy_and_redaction_secrets() {
    use vlie_sync_core::{
        BuildTool, SyncEnvironment,
        network::{settings_secrets_from, tool_proxy_from},
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-settings-dtd").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let settings = root.join("settings.xml");
    source.file(root.join(".mvn/maven.config"), "-s settings.xml");
    source.file(
        &settings,
        r#"<!DOCTYPE settings [<!ENTITY endpoint "proxy.example"><!ENTITY token "private-value">]>
        <settings><proxies><proxy><host>&endpoint;</host></proxy></proxies>
        <servers><server><password>&token;</password></server></servers></settings>"#,
    );
    let env: SyncEnvironment = std::iter::empty::<(&str, &str)>().collect();
    assert_eq!(
        tool_proxy_from(&source, BuildTool::Maven, &env, &root)
            .unwrap()
            .address,
        "proxy.example:8080"
    );
    assert_eq!(
        settings_secrets_from(&source, &env, &root, |_| false),
        ["private-value"]
    );
}
