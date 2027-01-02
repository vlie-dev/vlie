// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `[sync]` settings of a workspace in the freshness check: they reach
//! every sync, and a change to one makes the model stale (REQ-0678).

use vlie_sync_dispatch::{
    Freshness, ModelSyncOutcome, SyncCheckMode, SyncError, load_project_config, model_freshness,
    sync,
};

use super::{FixtureSync, failed, successful};
use crate::support::{EMPTY_GRADLE_MODEL, Workspace, write_script};

/// Workspace settings reach both explicit and automatic sync, and editing
/// the settings makes the model stale.
#[test]
fn sync_settings_reach_maven_and_automatic_sync() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let fixture = FixtureSync::default();
    workspace.write("pom.xml", "<project><profiles><profile><id>extra</id><modules><module>extra</module></modules></profile></profiles></project>");
    workspace.write("extra/pom.xml", "<project/>");
    workspace.write("src/main/java/Root.java", "class Root {}");
    workspace.write("extra/src/main/java/Example.java", "class Example {}");
    workspace.write(".vlie.toml", "[sync]\noffline = true\n[sync.maven]\nprofiles = ['extra']\nproperties = { feature = 'enabled' }\n");
    fixture.maven(
        root,
        |request| {
            for flag in ["-o", "-Pextra", "-Dfeature=enabled"] {
                assert!(
                    request.args.iter().any(|arg| arg == flag),
                    "missing {flag}: {:?}",
                    request.args
                );
            }
            Ok(successful())
        },
        &[".", "extra"],
    );
    let model = fixture.sync(root, &workspace.options()).unwrap();
    assert_eq!(model.modules.len(), 2);
    let before = fixture.maven_runs();
    workspace.write(".vlie.toml", "[sync]\ntimeout_secs = 600\noffline = true\n[sync.maven]\nprofiles = ['extra']\nproperties = { feature = 'enabled' }\n");
    assert!(matches!(
        model_freshness(root, &model),
        Freshness::Stale { .. }
    ));
    assert!(matches!(
        fixture.check(&workspace),
        ModelSyncOutcome::Synced { modules: 2 }
    ));
    assert!(fixture.maven_runs() > before);
}

#[test]
fn sync_settings_reach_gradle_and_track_init_scripts() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let fixture = FixtureSync::default();
    workspace.write("build.gradle", "plugins { id 'java' }");
    workspace.write("scripts/init.gradle", "// init");
    workspace.write(".vlie.toml", "[sync]\noffline = true\n[sync.gradle]\nproperties = { feature = 'enabled' }\ninit_scripts = ['scripts/init.gradle']\n");
    fixture.gradle(
        root,
        |request| {
            for flag in ["--offline", "-Pfeature=enabled"] {
                assert!(
                    request.args.iter().any(|arg| arg == flag),
                    "missing {flag}: {:?}",
                    request.args
                );
            }
            let init_script = request
                .current_dir
                .as_ref()
                .unwrap()
                .join("scripts/init.gradle");
            assert!(
                request
                    .args
                    .windows(2)
                    .any(|pair| pair[0] == "--init-script" && pair[1] == init_script.as_os_str())
            );
            Ok(successful())
        },
        EMPTY_GRADLE_MODEL,
    );
    let model = fixture.sync(root, &workspace.options()).unwrap();
    workspace.write("scripts/init.gradle", "// changed");
    assert!(matches!(
        model_freshness(root, &model),
        Freshness::Stale { .. }
    ));
    assert!(matches!(
        fixture.check(&workspace),
        ModelSyncOutcome::Synced { .. }
    ));
}

#[test]
fn sync_settings_hash_ignores_unrelated_configuration_and_comments() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let fixture = FixtureSync::default();
    workspace.write("build.gradle", "plugins { id 'java' }");
    fixture.gradle(root, |_| Ok(successful()), EMPTY_GRADLE_MODEL);
    let model = fixture.sync(root, &workspace.options()).unwrap();
    workspace.write(
        ".vlie.toml",
        "[project]\njava_version = 17\n[lint]\nenabled = false\n",
    );
    assert_eq!(model_freshness(root, &model), Freshness::Current);
    assert_eq!(fixture.check(&workspace), ModelSyncOutcome::Current);
    workspace.write(
        ".vlie.toml",
        "[sync]\noffline = true\n[lint]\nenabled = false\n",
    );
    assert!(matches!(
        model_freshness(root, &model),
        Freshness::Stale { .. }
    ));
    assert!(matches!(
        fixture.check(&workspace),
        ModelSyncOutcome::Synced { .. }
    ));
    let model = load_project_config(root).unwrap().unwrap();
    let before = fixture.gradle_runs();
    workspace.write(
        ".vlie.toml",
        "# comment\n[lint]\nenabled = true\n[sync]\noffline = true # same setting\n",
    );
    assert_eq!(model_freshness(root, &model), Freshness::Current);
    assert_eq!(fixture.check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(fixture.gradle_runs(), before);
    workspace.write(".vlie.toml", "[sync]\noffline = false\n");
    assert!(matches!(
        model_freshness(root, &model),
        Freshness::Stale { .. }
    ));
}

#[test]
fn sync_settings_timeout_kills_a_slow_build_tool() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write("build.gradle", "");
    workspace.write(".vlie.toml", "[sync]\ntimeout_secs = 1\n");
    write_script(&root.join("gradlew"), "exec sleep 60");
    let options = workspace
        .options()
        .capture_mode(vlie_sync_dispatch::CaptureMode::Disabled);
    assert!(matches!(
        sync(root, &options),
        Err(SyncError::Timeout { after, .. }) if after == std::time::Duration::from_secs(1)
    ));
}

#[test]
fn sync_settings_distinguish_cached_failures_from_overrides() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let fixture = FixtureSync::default();
    workspace.write("build.gradle", "");
    workspace.write(".vlie.toml", "[sync]\noffline = true\n");
    fixture.gradle(
        root,
        |request| {
            if request.args.iter().any(|arg| arg == "--offline") {
                Ok(successful())
            } else {
                Ok(failed("offline flag required"))
            }
        },
        EMPTY_GRADLE_MODEL,
    );
    let mut options = workspace.options();
    options.settings.offline = Some(false);
    assert!(fixture.sync(root, &options).is_err());
    assert!(matches!(
        fixture
            .ensure_model_current(
                root,
                &workspace.options(),
                SyncCheckMode::AutoSyncIncludingFirst
            )
            .unwrap(),
        ModelSyncOutcome::FirstSynced { .. }
    ));
}
