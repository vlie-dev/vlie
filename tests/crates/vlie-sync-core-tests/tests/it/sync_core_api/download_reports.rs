// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::Path;
    use std::process::{ExitStatus, Output};
    use vlie_sync_core::download::{DownloadFailure, DownloadFailureKind, failure, failures_from};
    use vlie_sync_core::{BuildTool, SyncEnvironment, SyncError, SyncOptions};
    use vlie_test_mocks::MemoryWorkspaceSource;

    fn read(
        output: &Output,
        proxy: Option<&str>,
        offline: bool,
    ) -> Vec<(DownloadFailureKind, Option<String>, String)> {
        let root = Path::new("/virtual/build");
        let source = MemoryWorkspaceSource::new(root);
        let environment: SyncEnvironment = proxy
            .map(|proxy| {
                let (host, port) = proxy.rsplit_once(':').unwrap();
                (
                    "GRADLE_OPTS",
                    format!("-Dhttps.proxyHost={host} -Dhttps.proxyPort={port}"),
                )
            })
            .into_iter()
            .collect();
        let mut options = SyncOptions::new(root.to_path_buf()).with_environment(environment);
        options.offline = offline;
        failures_from(&source, BuildTool::Gradle, output, root, &options)
            .into_iter()
            .map(|report| (report.kind, report.host, report.detail))
            .collect()
    }

    fn read_lines(text: &str, proxy: Option<&str>) -> (DownloadFailureKind, Option<String>) {
        let output = Output {
            status: ExitStatus::default(),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let (kind, host, _) = read(&output, proxy, false)
            .into_iter()
            .next()
            .expect("a download failure");
        (kind, host)
    }

    /// REQ-1140: what Maven and Gradle print for each kind of failure.
    #[test]
    fn each_report_has_its_kind_and_host() {
        use DownloadFailureKind as Kind;
        let maven = |tail: &str| {
            format!(
                "[ERROR] Could not transfer artifact a:b:pom:1 from/to private \
                 (https://repo.example/): {tail}"
            )
        };
        let gradle = |tail: &str| {
            format!("   > Could not GET 'https://repo.example/a/b/1/b-1.pom'.\n      > {tail}")
        };
        for (text, kind) in [
            (maven("HTTP Status: 407"), Kind::Proxy),
            (
                gradle("Received status code 407 from server: Proxy Authentication Required"),
                Kind::Proxy,
            ),
            (maven("HTTP Status: 401"), Kind::Credentials),
            (
                gradle("Received status code 401 from server: Unauthorized"),
                Kind::Credentials,
            ),
            (
                maven("status code: 403, reason phrase: Forbidden"),
                Kind::Credentials,
            ),
            (
                maven("(certificate_unknown) PKIX path building failed"),
                Kind::Certificate,
            ),
            (
                gradle("PKIX path building failed: unable to find valid certification path"),
                Kind::Certificate,
            ),
            (
                maven("Connect to repo.example:443 failed: Connection refused"),
                Kind::Unreachable,
            ),
            (
                maven("repo.example:443 failed to respond"),
                Kind::Unreachable,
            ),
            (
                "[ERROR] Could not find artifact a:b:jar:2 in private (https://repo.example/)"
                    .into(),
                Kind::NotFound,
            ),
        ] {
            assert_eq!(
                read_lines(&text, None),
                (kind, Some("repo.example".into())),
                "{text}"
            );
        }
        assert_eq!(
            read_lines(
                "   > Could not find a:b:9.\n     Searched in the following locations:\n       \
                 - https://repo.example/a/b/9/b-9.pom",
                None
            ),
            (Kind::NotFound, Some("repo.example".into()))
        );
        assert_eq!(
            read_lines(
                &maven("Connect to 127.0.0.1:1 [/127.0.0.1] failed: Connection refused"),
                Some("127.0.0.1:1"),
            )
            .0,
            Kind::Proxy
        );
        assert_eq!(
            read_lines(
                "No cached version of a:b:1 available for offline mode.",
                None
            )
            .0,
            Kind::Offline
        );
    }

    /// REQ-1140: each repository keeps its own failure, a line without a URL
    /// takes the host of the report around it only, and no other.
    #[test]
    fn each_failure_keeps_its_own_host() {
        use DownloadFailureKind as Kind;
        let text = "\
* What went wrong:
   > Could not GET 'https://one.example/a.pom'.
      > Received status code 401 from server: Unauthorized
   > Could not GET 'https://two.example/b.pom'.
      > Received status code 407 from server: Proxy Authentication Required
   > Received status code 404 from server
   > java.net.UnknownHostException: three.example: Name or service not known
";
        let output = Output {
            status: ExitStatus::default(),
            stdout: Vec::new(),
            stderr: text.as_bytes().to_vec(),
        };
        let found: Vec<_> = read(&output, None, false)
            .into_iter()
            .map(|(kind, host, _)| (kind, host))
            .collect();
        let host = |name: &str| Some(name.to_owned());
        assert_eq!(
            found,
            [
                (Kind::Proxy, host("two.example")),
                (Kind::Credentials, host("one.example")),
                (Kind::NotFound, None),
                (Kind::Unreachable, host("three.example")),
            ]
        );
    }

    /// REQ-1140: Maven Resolver puts failures from several repositories on
    /// one line. The selected cause keeps its own host, even when a fallback
    /// repository is a local file URL or reports a more severe error.
    #[test]
    fn maven_additional_failures_keep_their_own_hosts() {
        use DownloadFailureKind as Kind;
        let host = |name: &str| Some(name.to_owned());
        let read_reports = |text: &str| {
            let output = Output {
                status: ExitStatus::default(),
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
            };
            read(&output, None, false)
                .into_iter()
                .map(|(kind, host, _)| (kind, host))
                .collect::<Vec<_>>()
        };
        let primary = "[FATAL] Non-resolvable parent POM for com.acme:app:1.0: Could not transfer \
            artifact com.acme:parent:pom:1.0 from/to private (https://repo.vlie.test/): HTTP Status: 407 \
            (additional failures: com.acme:parent:pom:1.0 from central: Could not find artifact \
            com.acme:parent:pom:1.0 in central (file:///tmp/empty-central); \
            com.acme:parent:pom:1.0 from secondary: Could not transfer artifact com.acme:parent:pom:1.0 \
            from/to secondary (https://secondary.example/): HTTP Status: 401) and 'parent.relativePath' \
            points at no local POM";
        assert_eq!(
            read_reports(primary),
            [
                (Kind::Proxy, host("repo.vlie.test")),
                (Kind::Credentials, host("secondary.example")),
                (Kind::NotFound, None),
            ]
        );
        let reverse = "[ERROR] Could not find artifact a:b:pom:1 in primary (https://first.example/) \
            (additional failures: a:b:pom:1 from private: Could not transfer artifact a:b:pom:1 \
            from/to private (https://private.example/): HTTP Status: 401; reason: Unauthorized; \
            a:b:pom:1 from another: Could not transfer artifact a:b:pom:1 from/to another \
            (https://another.example/): HTTP Status: 401)";
        assert_eq!(
            read_reports(reverse),
            [
                (Kind::Credentials, host("private.example")),
                (Kind::Credentials, host("another.example")),
                (Kind::NotFound, host("first.example")),
            ]
        );
    }

    /// REQ-1140: Maven 3.10 offline on a repository that holds no plugin
    /// only says that it found none for the prefix. Online, the build may
    /// name a prefix that doesn't exist.
    #[test]
    fn an_unresolved_goal_prefix_is_a_download_failure_only_offline() {
        let prefix = "[ERROR] No plugin found for prefix 'help' in the current project and in the \
                      plugin groups [org.apache.maven.plugins, org.codehaus.mojo] available from \
                      the repositories [local (/tmp/repository), central \
                      (https://repo.maven.apache.org/maven2)]\n";
        let output = Output {
            status: ExitStatus::default(),
            stdout: prefix.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let root = tempfile::tempdir().expect("a workspace");
        let mut options = SyncOptions::new(root.path().to_path_buf());
        options.offline = true;
        let error = failure(BuildTool::Maven, &output, root.path(), &options);
        assert!(
            matches!(
                &error,
                Some(SyncError::Download(failures))
                    if matches!(
                        failures.as_slice(),
                        [DownloadFailure { kind: DownloadFailureKind::Offline, offline: true, .. }]
                    )
            ),
            "{error:?}"
        );
        options.offline = false;
        let error = failure(BuildTool::Maven, &output, root.path(), &options);
        assert!(error.is_none(), "{error:?}");
    }

    /// REQ-1140: a repository a build tool or its wrapper couldn't reach is
    /// a download failure, and an unrelated failure is none.
    #[test]
    fn an_unreachable_repository_is_a_download_failure() {
        use DownloadFailureKind as Kind;
        let maven = "[INFO] building\n[ERROR] Failed to execute goal on project p: Could not \
                     transfer artifact a:b:pom:1 from/to central: \
                     java.net.UnknownHostException: repo.maven.apache.org\n";
        let central = Some("repo.maven.apache.org".to_owned());
        assert_eq!(
            read_lines(maven, None),
            (Kind::Unreachable, central.clone())
        );
        let curl = "curl: (6) Could not resolve host: repo.maven.apache.org\n";
        assert_eq!(read_lines(curl, None), (Kind::Unreachable, central));
        let wget = "wget: unable to resolve host address 'services.gradle.org'\n";
        assert_eq!(read_lines(wget, None), (Kind::Unreachable, None));
        let output = Output {
            status: ExitStatus::default(),
            stdout: Vec::new(),
            stderr: b"error: cannot find symbol\n".to_vec(),
        };
        assert!(read(&output, None, false).is_empty());
    }

    #[test]
    fn every_kind_has_its_own_message() {
        use DownloadFailureKind as Kind;
        let message = |kind| {
            DownloadFailure {
                kind,
                host: Some("repo.example".into()),
                settings: None,
                detail: String::new(),
                offline: false,
            }
            .to_string()
        };
        let kinds = [
            Kind::Proxy,
            Kind::Credentials,
            Kind::Certificate,
            Kind::NotFound,
            Kind::Unreachable,
            Kind::Offline,
        ];
        let messages: std::collections::BTreeSet<String> = kinds.map(message).into_iter().collect();
        assert_eq!(messages.len(), kinds.len());
    }

    #[test]
    fn bazel_404_offline_and_gradle_multiline_search_locations_are_classified() {
        use DownloadFailureKind as Kind;
        assert_eq!(
            read_lines(
                "Error downloading [https://repo.example/a.jar]: GET returned 404 Not Found\n",
                None
            ),
            (Kind::NotFound, Some("repo.example".into()))
        );
        let warn_output = Output {
            status: ExitStatus::default(),
            stdout: b"WARNING: Download from https://mirror.example/a.jar failed: GET returned 404 Not Found\n\
                      WARNING: Repository '@foo' may be out of date because fetching is disabled\n"
                .to_vec(),
            stderr: Vec::new(),
        };
        assert!(read(&warn_output, None, false).is_empty());
        assert_eq!(
            read_lines(
                "ERROR: --nofetch is set and fetching repositories is disabled\n",
                None
            ),
            (Kind::Offline, None)
        );
        let gradle = "\
Could not find com.example:lib:1.0.\n\
Searched in the following locations:\n\
  - file:/home/u/.m2/repository/com/example/lib/1.0/lib-1.0.pom\n\
  - https://maven.corp.example/com/example/lib/1.0/lib-1.0.pom\n";
        assert_eq!(
            read_lines(gradle, None),
            (Kind::NotFound, Some("maven.corp.example".into()))
        );
        assert_eq!(
            read_lines(
                "java.net.UnknownHostException: Name or service not known",
                None
            ),
            (Kind::Unreachable, None)
        );
    }
}

#[test]
fn download_reports_match_for_process_port_and_os_command_outputs() {
    use std::process::{ExitStatus, Output};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::download::{DownloadFailureKind, failures};
    use vlie_sync_core::{BuildTool, SyncOptions};

    let root = tempfile::tempdir().unwrap();
    let options = SyncOptions::new(root.path().to_path_buf())
        .with_environment(std::iter::empty::<(&str, &str)>().collect());
    let stderr =
        b"ERROR: Download from https://missing.example/item failed: status code 404\n".to_vec();
    let stdout = b"[ERROR] Could not transfer artifact g:a:1 (https://private.example/repo): status code: 401\n".to_vec();
    let os = Output {
        status: ExitStatus::default(),
        stdout: stdout.clone(),
        stderr: stderr.clone(),
    };
    let port = ProcessOutput {
        success: false,
        code: Some(3),
        stdout,
        stderr,
    };
    let expected = failures(BuildTool::Bazel, &os, root.path(), &options);
    assert_eq!(
        failures(BuildTool::Bazel, &port, root.path(), &options),
        expected
    );
    assert!(
        expected
            .iter()
            .any(|entry| entry.kind == DownloadFailureKind::Credentials
                && entry.host.as_deref() == Some("private.example"))
    );
    assert!(
        expected
            .iter()
            .any(|entry| entry.kind == DownloadFailureKind::NotFound
                && entry.host.as_deref() == Some("missing.example"))
    );
}

#[test]
fn download_reports_name_the_file_responsible_for_each_network_setting() {
    use std::path::Path;
    use vlie_core::ProcessOutput;
    use vlie_sync_core::download::{DownloadFailureKind, failures_from};
    use vlie_sync_core::{BuildTool, SyncOptions};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new("/virtual/build");
    let user_home = Path::new("/virtual/home/.gradle");
    let mut source = MemoryWorkspaceSource::new(root);
    let project_props = root.join("gradle.properties");
    let user_props = user_home.join("gradle.properties");
    source.file(
        &user_props,
        "systemProp.https.proxyHost=proxy.example\nsystemProp.https.proxyPort=8080",
    );
    source.file(
        &project_props,
        "systemProp.javax.net.ssl.trustStore=custom.jks",
    );
    let options = SyncOptions::new(root.to_path_buf())
        .with_environment([("GRADLE_USER_HOME", user_home)].into_iter().collect());
    let output = ProcessOutput {
        success: false,
        code: Some(1),
        stdout: Vec::new(),
        stderr: b"Could not GET 'https://repo.example/a.jar'.\n  > Connect to proxy.example:8080 failed: Connection refused\nCould not GET 'https://cert.example/b.jar'.\n  > PKIX path building failed\n".to_vec(),
    };
    let reports = failures_from(&source, BuildTool::Gradle, &output, root, &options);
    assert!(
        reports
            .iter()
            .any(|item| item.kind == DownloadFailureKind::Proxy
                && item.host.as_deref() == Some("repo.example")
                && item.settings.as_ref() == Some(&user_props)),
        "{reports:?}"
    );
    assert!(
        reports
            .iter()
            .any(|item| item.kind == DownloadFailureKind::Certificate
                && item.host.as_deref() == Some("cert.example")
                && item.settings.as_ref() == Some(&project_props)),
        "{reports:?}"
    );
}
