// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a real Maven and Gradle sync says of each way a download fails behind
//! a proxy that needs a password, against a repository that needs credentials
//! and whose certificate a private authority signed (REQ-1140). The syncs that
//! succeed, from a terminal and from an editor, are the client's tests.

mod fixture;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_fixtures::testing::lacks;
use vlie_sync_dispatch::{
    CaptureMode, DownloadFailureKind, SyncEnvironment, SyncError, SyncOptions, sync,
};

use self::fixture::{
    HOST, Network, PROXY_PASSWORD, REPOSITORY_PASSWORD, SECRETS, WRONG_PASSWORD, gradle_files,
    java_home, maven_pom, on_path,
};
use super::support::Workspace;

/// What a sync said: the error it ended with, if any, and its progress lines.
struct Said {
    error: Option<SyncError>,
    lines: String,
}

impl Said {
    fn of(root: &Path, options: SyncOptions) -> Self {
        let lines = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&lines);
        let options = options
            .capture_mode(CaptureMode::Disabled)
            .with_progress(move |line| {
                let mut lines = sink.lock();
                lines.push_str(line);
                lines.push('\n');
            });
        let error = sync(root, &options).err();
        let lines = lines.lock().clone();
        Self { error, lines }
    }

    /// REQ-1140: no message and no file the sync wrote holds a password.
    fn keeps_secrets(&self, root: &Path) {
        let mut said = format!("{:?}{}", self.error, self.lines);
        if let Some(error) = &self.error {
            said.push_str(&error.to_string());
        }
        for file in fs::read_dir(root.join(".vlie"))
            .into_iter()
            .flatten()
            .flatten()
        {
            said.push_str(&fs::read_to_string(file.path()).unwrap_or_default());
        }
        for secret in SECRETS {
            assert!(!said.contains(secret), "{secret} in {said}");
        }
    }

    fn failed_with(&self, kind: DownloadFailureKind, file: &str) {
        let Some(SyncError::Download(failures)) = &self.error else {
            panic!("no download failure: {:?}\n{}", self.error, self.lines);
        };
        let failure = failures.first().expect("a failure");
        assert_eq!(failure.kind, kind, "{failure}");
        assert_eq!(failure.host.as_deref(), Some(HOST), "{failure}");
        assert!(failure.to_string().contains(file), "{failure}");
    }
}

/// This process's environment with `overrides` over it, excluding any host
/// read-only Gradle dependency cache so tests stay isolated from the user's
/// `~/.gradle`.
fn environment(overrides: &[(&str, String)]) -> SyncEnvironment {
    std::env::vars_os()
        .filter(|(name, _)| name != "GRADLE_RO_DEP_CACHE")
        .chain(
            overrides
                .iter()
                .map(|(name, value)| (name.into(), value.into())),
        )
        .collect()
}

#[test]
fn maven_reports_why_a_private_repository_download_failed() {
    let java = java_home();
    if lacks("a JDK", java.is_some()) || lacks("mvn on PATH", on_path("mvn").is_some()) {
        return;
    }
    let network = Network::start(&java.expect("a JDK"));
    let workspace = Workspace::trusted();
    workspace.write("pom.xml", &maven_pom("1.0"));
    let failed = |trust: bool, kind| {
        let mut variables = network.maven_variables(trust);
        variables.push(network.proxy_variable());
        let options = workspace
            .options()
            .with_environment(environment(&variables));
        let said = Said::of(&workspace.root, options);
        said.keeps_secrets(&workspace.root);
        said.failed_with(kind, "settings.xml");
    };

    network.write_maven_settings(WRONG_PASSWORD, REPOSITORY_PASSWORD);
    failed(true, DownloadFailureKind::Proxy);
    network.write_maven_settings(PROXY_PASSWORD, WRONG_PASSWORD);
    failed(true, DownloadFailureKind::Credentials);
    network.write_maven_settings(PROXY_PASSWORD, REPOSITORY_PASSWORD);
    failed(false, DownloadFailureKind::Certificate);
    workspace.write("pom.xml", &maven_pom("9.0"));
    failed(true, DownloadFailureKind::NotFound);
}

#[test]
fn gradle_reports_why_a_private_repository_download_failed() {
    let java = java_home();
    if lacks("a JDK", java.is_some()) || lacks("gradle on PATH", on_path("gradle").is_some()) {
        return;
    }
    let network = Network::start(&java.expect("a JDK"));
    let workspace = Workspace::trusted();
    for (path, text) in gradle_files() {
        workspace.write(path, &text);
    }
    // A lenient resolution drops the library, says why, and keeps the failure
    // in the model.
    let dropped = |kind: DownloadFailureKind, says: &str| {
        let options = workspace
            .options()
            .with_environment(environment(&network.gradle_variables()));
        let said = Said::of(&workspace.root, options);
        said.keeps_secrets(&workspace.root);
        let report = format!("{:?}\n{}", said.error, said.lines);
        assert!(report.contains(says), "{report}");
        assert!(report.contains(HOST), "{report}");
        assert!(report.contains("gradle.properties"), "{report}");
        let model = vlie_sync_dispatch::load_project_config(&workspace.root)
            .expect("the model reads")
            .expect("a model");
        let kept: Vec<_> = model
            .failed_builds
            .iter()
            .flat_map(|build| &build.downloads)
            .map(|failure| failure.kind)
            .collect();
        assert!(kept.contains(&kind), "{kept:?}\n{report}");
    };

    network.write_gradle_settings(WRONG_PASSWORD, REPOSITORY_PASSWORD, true);
    dropped(DownloadFailureKind::Proxy, "failed at the proxy");
    network.write_gradle_settings(PROXY_PASSWORD, WRONG_PASSWORD, true);
    dropped(
        DownloadFailureKind::Credentials,
        "the credentials were refused",
    );
    network.write_gradle_settings(PROXY_PASSWORD, REPOSITORY_PASSWORD, false);
    dropped(
        DownloadFailureKind::Certificate,
        "certificate isn't trusted",
    );
}
