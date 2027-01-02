// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;

use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_delivery::configuration::{ConfigurationNotices, descriptorless_configuration};
use vlie_lsp_delivery::refresh::Feature;
use vlie_lsp_delivery::{Delivery, Mode};
use vlie_lsp_session::delivery;
use vlie_lsp_session::diagnostics::Rendering;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::ServerState;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry, VlieDatabase};

/// The text of each notice the client is shown of the faults in `db`.
async fn shown(delivery: &mut Delivery, db: &VlieDatabase) -> Vec<String> {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let found = ConfigurationNotices(descriptorless_configuration(db));
    delivery.show_configuration_notices(&client, found);
    vlie_lsp_session::window::log_info(&client, "barrier");
    wire.until(|message| message["params"]["message"] == "barrier")
        .await;
    wire.seen()
        .iter()
        .filter(|message| message["method"] == "window/showMessage")
        .map(|message| message["params"]["message"].as_str().unwrap().to_owned())
        .collect()
}

async fn wait_for_snapshots(state: &ServerState) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background job snapshots settled");
}

#[tokio::test]
async fn missing_platform_notice_is_delivered_once_until_the_fault_clears() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
    let cp = ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    db.set_availability(AvailabilityLevel::FullSemantic);
    let mut delivery = Delivery::default();
    let first = shown(&mut delivery, &db).await;
    assert!(first.iter().any(|text| text.starts_with("J33062: ")));
    assert!(shown(&mut delivery, &db).await.is_empty());
    let jars = vec![JarEntry::jdk_companion("rt.jar".into(), [1; 16])];
    let installed = ClasspathInput::new(&db, jars.into());
    db.set_classpath(installed);
    assert!(shown(&mut delivery, &db).await.is_empty());
    db.set_classpath(cp);
    let returned = shown(&mut delivery, &db).await;
    assert_eq!(returned.len(), 1);
    assert!(returned[0].starts_with("J33062: "));
    std::fs::write(workspace.path().join("pom.xml"), "<project/>").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
    let cp = ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    db.set_availability(AvailabilityLevel::FullSemantic);
    assert!(descriptorless_configuration(&db).is_empty());
    let mut reports = vlie_lsp_delivery::descriptors::descriptor_reports(
        &db,
        Rendering::default(),
        &Default::default(),
        &Default::default(),
    )
    .into_reports();
    assert!(reports.any(|(path, report)| path.ends_with("pom.xml")
        && report.sources.iter().any(|d| d.code() == "J33062")));
}

#[tokio::test]
async fn configuration_notices_require_full_semantic_and_deliver_over_router() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();

    let mut early = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(&mut early.workspace.db, &mut early.workspace.vfs, &root);
    let empty_cp = ClasspathInput::new(&early.workspace.db, Vec::new().into());
    early.workspace.db.set_classpath(empty_cp);
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
    ] {
        early.workspace.db.set_availability(level);
        delivery::configuration_notices(&mut early);
        assert_eq!(
            crate::support::state::jobs_started(&early, "configuration diagnostics"),
            0
        );
    }

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        client
            .filter()
            .set_client(serde_json::json!({"window": {"showMessage": {}}}));
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        delivery::register(&mut router);
        router.event::<bool>(move |state, active| {
            if active {
                vlie_workspace::bootstrap_workspace(
                    &mut state.workspace.db,
                    &mut state.workspace.vfs,
                    &root,
                );
                let cp = ClasspathInput::new(&state.workspace.db, Vec::new().into());
                state.workspace.db.set_classpath(cp);
                state
                    .workspace
                    .db
                    .set_availability(AvailabilityLevel::FullSemantic);
                delivery::configuration_notices(state);
            } else {
                vlie_lsp_session::window::log_info(&state.client, "checked-repeat");
            }
            std::ops::ControlFlow::Continue(())
        });
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = crate::support::wire::Wire::over(client_io);
    client.emit(true).unwrap();
    let warning = wire
        .until(|m| {
            m["method"] == "window/showMessage"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("J33062: "))
        })
        .await;
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .starts_with("J33062: ")
    );
    wire.forget_seen();

    client.emit(true).unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    client.emit(false).unwrap();
    wire.until(|m| m["params"]["message"] == "checked-repeat")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/showMessage")
    );
    drop(wire);
    let _ = server_task.await;
}

#[tokio::test]
async fn baseline_and_descriptors_suppress_descriptorless_platform_advisories() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (plain_root, maven_root) = (base.join("plain"), base.join("maven"));
    std::fs::create_dir_all(&plain_root).unwrap();
    std::fs::create_dir_all(&maven_root).unwrap();
    std::fs::write(plain_root.join("Plain.java"), "class Plain {}").unwrap();
    std::fs::write(maven_root.join("Maven.java"), "class Maven {}").unwrap();
    std::fs::write(maven_root.join("pom.xml"), "<project/>").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &plain_root);
    let cp = ClasspathInput::new(&db, Vec::new().into());
    db.set_classpath(cp);
    db.set_availability(AvailabilityLevel::FullSemantic);

    let unfiltered = descriptorless_configuration(&db);
    let j33062 = unfiltered.iter().find(|d| d.code() == "J33062").unwrap();
    let baseline_path = plain_root.join("baseline.jsonl");
    let record = serde_json::json!({
        "file": ".vlie/project.json",
        "code": j33062.code(),
        "message": j33062.message(),
    });
    std::fs::write(&baseline_path, format!("{record}\n")).unwrap();
    let baseline = Arc::new(vlie_workspace::read_baseline(&baseline_path, &plain_root).unwrap());
    let config = vlie_sync_dispatch::Config::default();
    let diag_cfg =
        vlie_workspace::diagnostics_config(&db, &config, &plain_root, None, Some(baseline));
    db.set_diagnostics_configs(vec![(vlie_core::logical_path(&plain_root), diag_cfg)]);
    assert!(
        descriptorless_configuration(&db)
            .iter()
            .all(|d| d.code() != "J33062")
    );

    let unbaselined = vlie_workspace::diagnostics_config(&db, &config, &plain_root, None, None);
    db.set_diagnostics_configs(vec![(vlie_core::logical_path(&plain_root), unbaselined)]);
    assert!(
        descriptorless_configuration(&db)
            .iter()
            .any(|d| d.code() == "J33062")
    );

    let mut maven_db = VlieDatabase::new();
    let mut maven_vfs = vlie_vfs::Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut maven_db, &mut maven_vfs, &maven_root);
    let maven_cp = ClasspathInput::new(&maven_db, Vec::new().into());
    maven_db.set_classpath(maven_cp);
    maven_db.set_availability(AvailabilityLevel::FullSemantic);
    assert!(descriptorless_configuration(&maven_db).is_empty());
}

#[tokio::test]
async fn configuration_changed_triggers_notices_and_mode_specific_refresh_or_push() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    std::fs::write(root.join("A.kt"), "class A").unwrap();

    for mode in [Mode::Push, Mode::Pull] {
        let mut state = crate::support::state::closed_state();
        let mut capabilities = serde_json::json!({
            "workspace": {
                "diagnostics": {"refreshSupport": true},
                "semanticTokens": {"refreshSupport": true},
                "inlayHint": {"refreshSupport": true},
            }
        });
        if mode == Mode::Pull {
            capabilities["textDocument"] = serde_json::json!({"diagnostic": {}});
        }
        state.client.filter().set_client(capabilities);
        state
            .delivery
            .configure(state.client.filter(), state.encoding);

        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &root,
        );
        let cp = ClasspathInput::new(&state.workspace.db, Vec::new().into());
        state.workspace.db.set_classpath(cp);
        state
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);

        delivery::configuration_changed(&mut state);
        assert_eq!(
            crate::support::state::jobs_started(&state, "configuration diagnostics"),
            1
        );
        assert_eq!(
            crate::support::state::jobs_started(&state, "publish"),
            u64::from(mode == Mode::Push)
        );
        let due = crate::support::state::take_due(&mut state);
        assert!(due.contains(&Feature::Diagnostics) && due.contains(&Feature::InlayHints));
        wait_for_snapshots(&state).await;
    }
}
