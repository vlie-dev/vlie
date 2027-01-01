// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_core::download::{DownloadFailure, DownloadFailureKind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use vlie_sync_core::options::*;

#[test]
fn sync_options_builder() {
    let options = SyncOptions::new(PathBuf::from("/test"))
        .verbose_if(true)
        .offline_if(true)
        .resync_if(true)
        .timeout(Duration::from_secs(5))
        .with_build_system(Some(BuildTool::Gradle));

    assert!(options.verbose);
    assert!(options.offline);
    assert!(options.resync);
    assert_eq!(options.timeout, Duration::from_secs(5));
    assert_eq!(options.build_system, Some(BuildTool::Gradle));
}

#[test]
fn configured_sync_options_are_overridden_for_one_run() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".vlie.toml"),
        "[sync]\noffline = true\ntimeout_secs = 42\n",
    )
    .unwrap();
    let mut options = SyncOptions::new(dir.path().to_path_buf());
    let configured = options.configured(dir.path()).unwrap();
    assert!(configured.offline);
    assert_eq!(configured.timeout, Duration::from_secs(42));
    options.settings.offline = Some(false);
    options.settings.timeout_secs = Some(5);
    let overridden = options.configured(dir.path()).unwrap();
    assert!(!overridden.offline);
    assert_eq!(overridden.timeout, Duration::from_secs(5));
    assert!(
        SyncOptions::new(dir.path().to_path_buf())
            .configured(dir.path())
            .unwrap()
            .offline
    );
}

#[test]
fn configured_sync_options_merge_lists_and_properties_without_changing_trust_root() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(
        dir.path().join(".vlie.toml"),
        r#"
            [sync]
            offline = true
            [sync.maven]
            daemon = true
            profiles = ["configured"]
            properties = { shared = "config", keep = "maven" }
            [sync.gradle]
            properties = { shared = "config", keep = "gradle" }
            init_scripts = ["configured.gradle"]
            [sync.bazel]
            targets = ["//configured/..."]
        "#,
    )
    .unwrap();
    let mut options = SyncOptions::new(dir.path().to_path_buf())
        .offline_if(false)
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
        .with_bazel_targets(vec!["//override/...".into()]);
    options.settings.maven.daemon = Some(false);
    options.settings.maven.profiles = vec!["override".into()];
    options
        .settings
        .maven
        .properties
        .insert("shared".into(), "override".into());
    options
        .settings
        .gradle
        .properties
        .insert("shared".into(), "override".into());
    options.settings.gradle.init_scripts = vec!["override.gradle".into()];
    let configured = options.configured(&nested).unwrap();
    assert_eq!(configured.project_dir, dir.path());
    assert!(vlie_sync_core::ensure_workspace_trusted(&nested, &configured, "Gradle").is_ok());
    assert!(configured.offline);
    assert_eq!(configured.settings.offline, Some(true));
    assert_eq!(configured.settings.maven.daemon, Some(false));
    assert_eq!(configured.settings.maven.profiles, ["override"]);
    assert_eq!(configured.settings.maven.properties["shared"], "override");
    assert_eq!(configured.settings.maven.properties["keep"], "maven");
    assert_eq!(configured.settings.gradle.properties["shared"], "override");
    assert_eq!(configured.settings.gradle.properties["keep"], "gradle");
    assert_eq!(
        configured.settings.gradle.init_scripts,
        [PathBuf::from("override.gradle")]
    );
    assert_eq!(configured.settings.bazel.targets, ["//override/..."]);
    assert_eq!(
        configured.init_script_path(std::path::Path::new("override.gradle")),
        nested.canonicalize().unwrap().join("override.gradle")
    );
    assert_eq!(configured.cleanup_options().settings, Default::default());
    std::fs::write(dir.path().join(".vlie.toml"), "[sync]\noffline = false").unwrap();
    options.offline = true;
    let configured = options.configured(&nested).unwrap();
    assert!(configured.offline);
    assert_eq!(configured.settings.offline, Some(true));
}

/// A changed property value changes the digest, although the debug form of
/// the settings leaves the values out, and so does every other setting.
#[test]
fn each_setting_changes_the_settings_digest() {
    let plain = SyncOptions::new(PathBuf::from("/test"));
    assert_eq!(plain.settings_digest(), None);
    let digest = |change: &dyn Fn(&mut SyncOptions)| {
        let mut options = plain.clone();
        change(&mut options);
        options.settings_digest()
    };
    let token = |value: &'static str| {
        move |options: &mut SyncOptions| {
            let properties = &mut options.settings.maven.properties;
            properties.insert("token".into(), value.into());
        }
    };
    let digests = [
        plain.settings_digest(),
        digest(&token("one")),
        digest(&token("two")),
        digest(&|o| {
            let properties = &mut o.settings.gradle.properties;
            properties.insert("token".into(), "one".into());
        }),
        digest(&|o| o.settings.gradle.init_scripts = vec!["a.gradle".into()]),
        digest(&|o| o.settings.maven.profiles = vec!["one".into()]),
        digest(&|o| o.settings.maven.daemon = Some(false)),
        digest(&|o| o.settings.bazel.targets = vec!["//a/...".into()]),
        digest(&|o| o.settings.offline = Some(false)),
        digest(&|o| o.timeout = Duration::from_secs(5)),
    ];
    for (index, one) in digests.iter().enumerate() {
        assert!(!digests[index + 1..].contains(one), "{index}");
    }
    assert_eq!(digest(&token("one")), digests[1]);
}

#[test]
fn sync_options_defaults() {
    let options = SyncOptions::new(PathBuf::from("/test"));
    assert!(!options.verbose);
    assert!(!options.offline);
    assert!(!options.resync);
    assert_eq!(options.timeout, DEFAULT_BUILD_TIMEOUT);
    assert!(options.build_system.is_none());
    assert_eq!(options.capture_mode, CaptureMode::Enabled);
}

/// REQ-6951: capture is on unless the caller turns it off.
#[test]
fn capture_mode_follows_the_callers_choice() {
    assert_eq!(CaptureMode::from_enabled(true), CaptureMode::Enabled);
    assert_eq!(CaptureMode::from_enabled(false), CaptureMode::Disabled);
    let options = SyncOptions::new(PathBuf::from("/test")).capture_mode(CaptureMode::Disabled);
    assert_eq!(options.capture_mode, CaptureMode::Disabled);
}

/// REQ-9515: each progress and warning line reaches the sink, in the
/// order the sync reported them.
#[test]
fn sync_options_progress_sink_receives_info_and_warnings_in_order() {
    let lines = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let options = SyncOptions::new(PathBuf::from("."))
        .with_progress(move |line| sink.lock().push(line.to_owned()));
    options.report_info("Maven run: help:effective-pom, 1.2 s");
    options.report_warn("Warning: partial sync");
    assert_eq!(
        *lines.lock(),
        vec![
            "Maven run: help:effective-pom, 1.2 s".to_string(),
            "Warning: partial sync".to_string(),
        ]
    );
}

/// REQ-0678: the start hook receives the build tool and first-sync flag.
#[test]
fn sync_options_on_start_hook_receives_start_event() {
    let events = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let options =
        SyncOptions::new(PathBuf::from(".")).with_on_start(move |start| sink.lock().push(start));
    options.notify_start(SyncStart {
        build_tool: "Gradle",
        first_sync: false,
    });
    options.notify_start(SyncStart {
        build_tool: "Maven",
        first_sync: true,
    });
    assert_eq!(
        *events.lock(),
        vec![
            SyncStart {
                build_tool: "Gradle",
                first_sync: false,
            },
            SyncStart {
                build_tool: "Maven",
                first_sync: true,
            },
        ]
    );
}

/// REQ-1141: a sync that finds no build tool says how to get one.
#[test]
fn a_missing_build_tool_says_how_to_get_one() {
    assert!(SyncError::NoGradle.to_string().contains("`gradle wrapper`"));
    assert!(SyncError::NoMaven.to_string().contains("install Maven"));
    let no_build = SyncError::NoBuild.to_string();
    assert!(no_build.contains("the directory that holds"), "{no_build}");
    let changed = SyncError::BuildFilesChanged.to_string();
    assert!(changed.contains("run `vlie sync` again"), "{changed}");
}

/// REQ-1140: a sync that couldn't reach the network suggests an offline
/// sync, unless it was one, and building the project once.
#[test]
fn a_network_failure_suggests_an_offline_sync_or_a_build() {
    let message = |kind, offline| {
        SyncError::Download(vec![DownloadFailure {
            kind,
            host: Some("repo.example".into()),
            settings: None,
            detail: "No cached version of a:b:1 available for offline mode.".into(),
            offline,
        }])
        .to_string()
    };
    let online = message(DownloadFailureKind::Unreachable, false);
    assert!(
        online.starts_with("network required but unavailable: repo.example"),
        "{online}"
    );
    assert!(online.contains("`vlie sync --offline`"), "{online}");
    assert!(online.contains("build the project once"), "{online}");
    let offline = message(DownloadFailureKind::Offline, true);
    assert!(!offline.contains("--offline"), "{offline}");
    assert!(offline.contains("build the project once"), "{offline}");
}

/// REQ-1130: a timeout names the tool and how long it ran.
#[test]
fn a_timeout_names_the_tool_and_its_duration() {
    let message = SyncError::Timeout {
        tool: BuildTool::Maven,
        after: Duration::from_secs(90),
    }
    .to_string();
    assert_eq!(message, "Maven did not finish within 90 s and was killed");
}

#[test]
fn invalid_settings_given_by_the_caller_name_no_file() {
    let root = tempfile::TempDir::new().unwrap();
    std::fs::write(root.path().join(".vlie.toml"), "[sync]\noffline = true\n").unwrap();
    let mut options = SyncOptions::new(root.path().to_path_buf());
    options.settings.timeout_secs = Some(0);
    let error = options.configured(root.path()).unwrap_err();
    assert!(matches!(error, SyncError::InvalidSettings(_)), "{error}");
    assert!(!error.to_string().contains(".vlie.toml"), "{error}");
}
