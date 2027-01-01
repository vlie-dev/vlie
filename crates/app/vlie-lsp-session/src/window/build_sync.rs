// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-change observations belong to the shared workspace. Only a disk
//! job resolves paths, probes trust and reads the reported build inputs.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_sync_dispatch::{
    BuildInput, BuildInputs, build_input_path, folder_holding, hash_build_input,
};

use crate::router::Router;
use crate::server::ServerState;
use crate::workspace::SyncMode;

use super::{SyncAccepted, log_error, log_warning, prompt_sync};

#[path = "build_sync_tracking.rs"]
mod tracking;

pub use tracking::BuildPrompts;

type FolderInputs = (PathBuf, Option<Arc<BuildInputs>>);

struct Observation {
    reported: PathBuf,
    physical: PathBuf,
    root: PathBuf,
    membership: Option<Arc<BuildInputs>>,
    outcome: Outcome,
}

enum Outcome {
    Read(BuildInput),
    Refused(String),
}

/// Select candidate build paths after configuration and model dispatch.
/// The disk worker checks whether discovery can actually reach the path.
pub fn candidate(state: &ServerState, path: &Path) -> bool {
    crate::disk_sync::is_build_file(path)
        || state
            .roots
            .iter()
            .any(|root| state.workspace.staleness.allows_file(root, path))
}

/// Select the deepest containing folder, or the first folder whose build
/// names an external input. The project crate owns physical identity and
/// the conventions of a build's input trees.
fn owner(roots: &[FolderInputs], reported: &Path, physical: &Path) -> Option<FolderInputs> {
    let admits =
        |inputs: &BuildInputs| inputs.contains_file(reported) || inputs.admits_file(physical);
    let containing_candidates: Vec<_> = roots
        .iter()
        .filter(|(root, inputs)| {
            inputs
                .as_deref()
                .map_or_else(|| BuildInputs::admits_root_file(root, physical), admits)
        })
        .map(|(root, _)| root.clone())
        .collect();
    if let Some(containing) = folder_holding(&containing_candidates, physical) {
        return roots.iter().find(|(root, _)| *root == containing).cloned();
    }
    roots
        .iter()
        .find(|(_, inputs)| inputs.as_deref().is_some_and(admits))
        .cloned()
}

/// Read one admitted input. Ordinary directory reports in plugin trees
/// need no warning; a known file replaced by a directory is a special input.
fn read_observation(
    memberships: &[FolderInputs],
    trust: &crate::server::FolderTrustProbe,
    policy: vlie_sync_dispatch::TrustPolicy,
    reported: PathBuf,
) -> Option<Observation> {
    let physical = build_input_path(&reported);
    let (root, membership) = owner(memberships, &reported, &physical)?;
    if physical.is_dir()
        && !membership.as_ref().is_some_and(|inputs| {
            inputs.contains_file(&physical) || inputs.contains_file(&reported)
        })
    {
        return None;
    }
    let outcome = if trust.is_trusted(&root) {
        Outcome::Read(hash_build_input(&physical))
    } else {
        Outcome::Refused(crate::sync::refusal_message(policy, &root))
    };
    Some(Observation {
        reported,
        physical,
        root,
        membership,
        outcome,
    })
}

/// Read the coalesced build paths off the writer, with the shared disk-only
/// admission. Its delivery gate checks the connection, workspace and watch
/// generation and the captured trust policy before installing any result.
pub fn changed(state: &mut ServerState, paths: Vec<PathBuf>) {
    if paths.is_empty() || state.roots.is_empty() {
        return;
    }
    let roots = state.roots.clone();
    let check = state.workspace.build_prompts.start(
        state.connection_id,
        paths.clone(),
        roots.clone(),
        state.workspace.watch.generation(),
    );
    check_paths(state, check, paths, &roots);
}

fn check_paths(state: &mut ServerState, check: u64, paths: Vec<PathBuf>, roots: &[PathBuf]) {
    let memberships: Vec<_> = roots
        .iter()
        .map(|root| {
            (
                root.clone(),
                state.workspace.staleness.inputs(root).cloned(),
            )
        })
        .collect();
    let watch_generation = state.workspace.watch.generation();
    let trust = state.folder_trust_probe();
    let policy = state.client_trust;
    let work = move || {
        paths
            .into_iter()
            .filter_map(|reported| read_observation(&memberships, &trust, policy, reported))
            .collect::<Vec<_>>()
    };
    let job = crate::executor::on_disk(state, roots, work, move |state, observations| {
        install(state, check, observations);
        Ok(())
    });
    let client = state.client.clone();
    let workspace = state.workspace.rebuilds.identity();
    vlie_runtime::context::spawn(async move {
        if let Err(error) = job.await {
            if error.code != async_lsp::ErrorCode::CONTENT_MODIFIED {
                log_error(
                    &client,
                    format!("build input check failed: {}", error.message),
                );
            }
            let _ = client.emit(Abandoned {
                check,
                workspace,
                watch_generation,
            });
        }
    });
}

struct Recheck {
    check: u64,
    workspace: Arc<()>,
    watch_generation: u64,
}

/// The new watch generation can admit live reports interrupted by indexing.
/// Send them to their original connections, which still own trust policy.
pub fn replay(state: &mut ServerState) {
    let identity = state.workspace.rebuilds.identity();
    let watch_generation = state.workspace.watch.generation();
    let mut abandoned = Vec::new();
    for (&check, pending) in &state.workspace.build_prompts.pending {
        if pending.replay
            && state
                .workspace
                .clients
                .get(&pending.connection)
                .is_none_or(|client| {
                    client
                        .client
                        .emit(Recheck {
                            check,
                            workspace: identity.clone(),
                            watch_generation,
                        })
                        .is_err()
                })
        {
            abandoned.push(check);
        }
    }
    for check in abandoned {
        state.workspace.build_prompts.finish(check);
    }
}

struct Abandoned {
    check: u64,
    workspace: Arc<()>,
    watch_generation: u64,
}

/// Release checks that could not return a result through disk admission.
pub(super) fn register(router: &mut Router<ServerState>) {
    router
        .event::<Abandoned>(|state, abandoned| {
            if Arc::ptr_eq(&abandoned.workspace, &state.workspace.rebuilds.identity()) {
                state
                    .workspace
                    .build_prompts
                    .abandon(abandoned.check, abandoned.watch_generation);
            }
            ControlFlow::Continue(())
        })
        .event::<Recheck>(|state, recheck| {
            if Arc::ptr_eq(&recheck.workspace, &state.workspace.rebuilds.identity())
                && recheck.watch_generation == state.workspace.watch.generation()
                && let Some((paths, roots)) = state.workspace.build_prompts.resume(
                    recheck.check,
                    state.connection_id,
                    recheck.watch_generation,
                )
            {
                check_paths(state, recheck.check, paths, &roots);
            }
            ControlFlow::Continue(())
        });
}

fn install(state: &mut ServerState, check: u64, observations: Vec<Observation>) {
    for observation in observations {
        if !state.workspace.build_prompts.accepts(check, &observation)
            || !state.roots.contains(&observation.root)
        {
            continue;
        }
        match observation.outcome {
            Outcome::Refused(message) => {
                log_error(&state.client, message);
                continue;
            }
            Outcome::Read(BuildInput::Unreadable) => log_warning(
                &state.client,
                format!(
                    "could not read build input {}",
                    observation.reported.display()
                ),
            ),
            Outcome::Read(BuildInput::NotRegular) => log_warning(
                &state.client,
                format!(
                    "build input {} is not a regular file",
                    observation.reported.display()
                ),
            ),
            Outcome::Read(_) => {}
        }
        let current = state
            .workspace
            .staleness
            .inputs(&observation.root)
            .map(Arc::as_ref);
        if !state
            .workspace
            .build_prompts
            .observe(check, &observation, current)
        {
            continue;
        }
        #[cfg(test)]
        {
            state.workspace.build_prompts.effects += 1;
        }
        let accepted = SyncAccepted(observation.root);
        match state.settings.sync {
            SyncMode::Automatic => {
                let _ = state.client.emit(accepted);
            }
            SyncMode::Ask => {
                let name = observation
                    .reported
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                prompt_sync(
                    state,
                    format!("{name} changed. Sync the project model?"),
                    accepted,
                );
            }
        }
    }
    state.workspace.build_prompts.finish(check);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn discover(root: &Path) -> Arc<BuildInputs> {
        Arc::new(vlie_sync_dispatch::check_model(root, None).1)
    }

    pub(super) fn observation(
        root: &Path,
        path: &Path,
        membership: &Arc<BuildInputs>,
        input: BuildInput,
    ) -> Observation {
        Observation {
            reported: path.to_path_buf(),
            physical: build_input_path(path),
            root: root.to_path_buf(),
            membership: Some(membership.clone()),
            outcome: Outcome::Read(input),
        }
    }

    pub(super) fn observe(
        prompts: &mut BuildPrompts,
        root: &Path,
        path: &Path,
        membership: &Arc<BuildInputs>,
        input: BuildInput,
    ) -> bool {
        let check = prompts.start(1, vec![path.to_path_buf()], vec![root.to_path_buf()], 0);
        let prompt = prompts.observe(
            check,
            &observation(root, path, membership, input),
            Some(membership),
        );
        prompts.finish(check);
        prompt
    }

    #[test]
    fn build_prompt_nested_repositories_are_never_admitted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let path = nested.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        let physical = build_input_path(&path);
        let correct = discover(root);
        assert!(correct.contains_file(&physical));
        for (marker, directory) in [
            (".git", true),
            (".git", false),
            (".hg", true),
            (".svn", true),
            (".jj", true),
        ] {
            let marker = nested.join(marker);
            if directory {
                std::fs::create_dir(&marker).unwrap();
            } else {
                std::fs::write(&marker, "gitdir: ../.git/modules/nested\n").unwrap();
            }
            let mut discovered = discover(root);
            let mut prompts = BuildPrompts::default();
            for _ in 0..2 {
                assert!(!discovered.contains_file(&physical));
                assert!(discovered.allows_file(&physical));
                let roots = [(root.to_path_buf(), Some(discovered.clone()))];
                assert!(owner(&roots, &path, &physical).is_none());
                assert!(owner(&[(root.to_path_buf(), None)], &path, &physical).is_none());
                let current = discover(root);
                prompts.reconcile(root, Some(&discovered), &current);
                assert!(prompts.asked.is_empty());
                discovered = current;
            }
            // Explicit nested workspace ownership still takes precedence.
            let own = discover(&nested);
            let roots = [
                (root.to_path_buf(), Some(discovered)),
                (nested.clone(), Some(own)),
            ];
            assert_eq!(owner(&roots, &path, &physical).unwrap().0, nested);
            if directory {
                std::fs::remove_dir(&marker).unwrap();
            } else {
                std::fs::remove_file(&marker).unwrap();
            }
        }
    }

    #[tokio::test]
    async fn build_prompt_directory_and_failed_read_logging() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let package = root.join("buildSrc/src/main/java/package");
        std::fs::create_dir_all(&package).unwrap();
        let path = package.join("Plugin.java");
        std::fs::write(&path, "class Plugin {}\n").unwrap();
        let live = discover(root);
        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        let mut state = ServerState::new(client);
        state.roots = vec![root.to_path_buf()];
        state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientTrusted;
        let roots = [(root.to_path_buf(), Some(live.clone()))];
        assert!(
            read_observation(
                &roots,
                &state.folder_trust_probe(),
                state.client_trust,
                package
            )
            .is_none()
        );
        let check = state.workspace.build_prompts.start(
            state.connection_id,
            vec![path.clone()],
            state.roots.clone(),
            state.workspace.watch.generation(),
        );
        let unreadable = Observation {
            membership: None,
            ..observation(root, &path, &live, BuildInput::Unreadable)
        };
        install(&mut state, check, vec![unreadable]);
        let warning = wire
            .until(|message| message["method"] == "window/logMessage")
            .await;
        assert_eq!(warning["params"]["type"], 2);
        assert!(
            warning["params"]["message"]
                .as_str()
                .unwrap()
                .contains("could not read build input")
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let special = read_observation(
            &roots,
            &state.folder_trust_probe(),
            state.client_trust,
            path.clone(),
        )
        .unwrap();
        assert!(matches!(
            special.outcome,
            Outcome::Read(BuildInput::NotRegular)
        ));
        let check = state.workspace.build_prompts.start(
            state.connection_id,
            vec![path],
            state.roots.clone(),
            state.workspace.watch.generation(),
        );
        install(&mut state, check, vec![special]);
        let warning = wire
            .until(|message| message["method"] == "window/logMessage")
            .await;
        assert_eq!(warning["params"]["type"], 2);
        assert!(
            warning["params"]["message"]
                .as_str()
                .unwrap()
                .contains("is not a regular file")
        );
        assert_eq!(state.workspace.build_prompts.effects, 0);
    }

    /// Use the real disconnect and register paths with independent editors
    /// sharing the same workspace data. A surviving report can deliver
    /// immediately, or re-enter disk admission after a subsequent reload.
    #[tokio::test]
    async fn build_prompt_disconnect_preserves_surviving_connection_checks() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept");
        let departed = dir.path().join("departed");
        std::fs::create_dir(&kept).unwrap();
        std::fs::create_dir(&departed).unwrap();
        let path = kept.join("pom.xml");
        let departed_path = departed.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        std::fs::write(&departed_path, "<project/>").unwrap();
        let mut b = ServerState::for_test();
        b.roots = vec![kept.clone()];
        b.connection_roots = Some(b.roots.clone());
        b.register_connection();
        let mut a = ServerState::for_test();
        a.roots = vec![departed.clone()];
        a.connection_roots = Some(a.roots.clone());
        std::mem::swap(&mut a.workspace, &mut b.workspace);
        a.register_connection();
        std::mem::swap(&mut a.workspace, &mut b.workspace);
        b.register_connection();
        let live = discover(&kept);
        let departed_live = discover(&departed);
        let old_generation = b.workspace.watch.generation();
        let check = b.workspace.build_prompts.start(
            b.connection_id,
            vec![path.clone(), departed_path.clone()],
            b.roots.clone(),
            old_generation,
        );
        std::mem::swap(&mut a.workspace, &mut b.workspace);
        a.disconnect_connection();
        std::mem::swap(&mut a.workspace, &mut b.workspace);
        let reading = Observation {
            membership: None,
            ..observation(&kept, &path, &live, hash_build_input(&path))
        };
        let retired = observation(
            &departed,
            &departed_path,
            &departed_live,
            hash_build_input(&departed_path),
        );
        assert!(b.workspace.build_prompts.accepts(check, &reading));
        assert!(!b.workspace.build_prompts.accepts(check, &retired));
        assert_eq!(
            b.workspace.build_prompts.pending[&check].roots.as_slice(),
            std::slice::from_ref(&kept)
        );
        // The next writer turn may reload the database and watch generation
        // for the shrunken root union. The report remains scoped to B.
        b.workspace.started = true;
        assert!(b.register_connection());
        assert!(!b.workspace.build_prompts.accepts(check, &reading));
        b.workspace.build_prompts.abandon(check, old_generation);
        let (_, replay_roots) = b
            .workspace
            .build_prompts
            .resume(check, b.connection_id, b.workspace.watch.generation())
            .unwrap();
        assert_eq!(replay_roots.as_slice(), std::slice::from_ref(&kept));
        // An abandoned outcome from the old attempt cannot clear the new.
        b.workspace.build_prompts.abandon(check, old_generation);
        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        b.client = client;
        install(&mut b, check, vec![reading, retired]);
        let prompt = wire
            .until(|message| message["method"] == "window/showMessageRequest")
            .await;
        assert_eq!(
            prompt["params"]["message"],
            "pom.xml changed. Sync the project model?"
        );
        assert_eq!(b.workspace.build_prompts.effects, 1);
        assert_eq!(b.workspace.build_prompts.asked.len(), 1);
    }

    async fn inspect_until(
        wire: &mut crate::guard::test_wire::Wire,
        id: &mut i64,
        method: &str,
        ready: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                *id += 1;
                wire.send_request(*id, method, serde_json::Value::Null)
                    .await;
                let result = wire.response(*id).await["result"].clone();
                if ready(&result) {
                    return result;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("build observations and discovery settled")
    }

    /// The effective user configuration participates in freshness discovery
    /// but every edit follows configuration dispatch in both sync modes.
    #[tokio::test]
    async fn build_prompt_user_configuration_uses_config_dispatch() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
        use serde_json::{Value, json};
        const CHILD: &str = "VLIE_TEST_BUILD_PROMPT_CONFIG_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "window::build_sync::tests::build_prompt_user_configuration_uses_config_dispatch"])
                .env(CHILD, "1")
                .env("XDG_CONFIG_HOME", home.path())
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(
                result.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        enum Inspect {}
        impl Request for Inspect {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/inspectConfigPrompt");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        let user = vlie_sync_dispatch::config::user_config_path().unwrap();
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        std::fs::write(&user, "[format]\nindent_width = 2\n").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let physical = build_input_path(&user);
        let mut wire = crate::guard::test_wire::Wire::serve(move |router| {
            router.request::<Inspect, _>(move |state, _| {
                let root = &state.roots[0];
                let width = state.workspace.project_configs.first().map(|(_, config)| {
                    config.format.resolve(vlie_core::Language::Java, &root.join("A.java"), Default::default()).indent_width
                });
                std::future::ready(Ok(json!({
                    "member": state.workspace.staleness.inputs(root).is_some_and(|inputs| inputs.contains_file(&physical)),
                    "checks": state.workspace.build_prompts.next,
                    "effects": state.workspace.build_prompts.effects,
                    "width": width,
                    "automatic": state.settings.sync == SyncMode::Automatic,
                })))
            });
        });
        wire.initialize_ready(json!({"rootUri": crate::uri::from_path(dir.path()).0,
            "capabilities": {}, "initializationOptions": {"trusted": true}, "trace": "messages"}))
            .await;
        let mut id = 0;
        let initial = inspect_until(&mut wire, &mut id, "test/inspectConfigPrompt", |result| {
            result["member"] == true
        })
        .await;
        for (mode, width) in [("ask", 4), ("automatic", 6)] {
            wire.notify(
                "workspace/didChangeConfiguration",
                json!({"settings": {"vlie": {"sync": mode}}}),
            )
            .await;
            std::fs::write(&user, format!("[format]\nindent_width = {width}\n")).unwrap();
            wire.notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": crate::uri::from_path(&user).0, "type": 2}]}),
            )
            .await;
            let changed = inspect_until(&mut wire, &mut id, "test/inspectConfigPrompt", |result| {
                result["width"] == width && result["automatic"] == (mode == "automatic")
            })
            .await;
            assert_eq!(changed["checks"], initial["checks"]);
            assert_eq!(changed["effects"], 0);
        }
    }

    /// The real watched-file notification can queue its hash behind disk
    /// admission while an interactive request continues on the writer.
    #[tokio::test]
    async fn build_prompt_watcher_uses_disk_admission_without_a_snapshot() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
        use serde_json::{Value, json};

        enum Hold {}
        impl Request for Hold {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/holdBuildDisk");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        enum Inspect {}
        impl Request for Inspect {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/inspectBuildPrompt");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("build.gradle.kts");
        let physical = build_input_path(&path);
        let (entered, wait) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let held = parking_lot::Mutex::new(Some((entered, blocked)));
        let scheduler = vlie_runtime::scheduler::Scheduler::new(1, 1).unwrap();
        let mut wire = crate::guard::test_wire::Wire::serve_with_scheduler(
            scheduler,
            move |router| {
                router
                .request::<Hold, _>(move |state, _| {
                    let (entered, blocked) = held.lock().take().unwrap();
                    crate::executor::on_disk(state, &state.roots, move || {
                        entered.send(()).unwrap();
                        blocked.recv().unwrap();
                    }, |_, ()| Ok(Value::Null))
                })
                .request::<Inspect, _>(move |state, _| {
                    std::future::ready(Ok(json!({
                        "pending": state.workspace.build_prompts.pending.len(),
                        "asked": state.workspace.build_prompts.asked.len(),
                        "snapshots": state.workspace.db.outstanding_snapshots(),
                        "watch_generation": state.workspace.watch.generation(),
                        "checks": state.workspace.build_prompts.next,
                        "effects": state.workspace.build_prompts.effects,
                        "member": state.roots.first().and_then(|root| state.workspace.staleness.inputs(root)).is_some_and(|inputs| inputs.contains_file(&physical)),
                    })))
                });
            },
        );
        wire.initialize_ready(json!({
            "rootUri": crate::uri::from_path(dir.path()).0,
            "capabilities": {},
            "initializationOptions": {"trusted": true},
            "trace": "messages"
        }))
        .await;
        wire.wait_for_usage_collection().await;
        wire.send_request(1, "test/holdBuildDisk", Value::Null)
            .await;
        tokio::time::timeout(std::time::Duration::from_secs(10), wait)
            .await
            .unwrap()
            .unwrap();
        std::fs::write(&path, [0xff]).unwrap();
        wire.notify(
            "workspace/didChangeWatchedFiles",
            json!({
                "changes": [{"uri": crate::uri::from_path(&path).0, "type": 1}]
            }),
        )
        .await;
        wire.send_request(2, "test/inspectBuildPrompt", Value::Null)
            .await;
        let held = wire.response(2).await;
        assert!(held["result"]["pending"].as_u64().unwrap() > 0);
        assert_eq!(held["result"]["asked"], 0);
        assert_eq!(held["result"]["snapshots"], 0);
        // A live report must also survive a watch generation restart. The
        // old scheduled hash cannot deliver; indexing admits a fresh check.
        wire.notify(
            "workspace/didChangeWorkspaceFolders",
            json!({
                "event": {"added": [], "removed": []}
            }),
        )
        .await;
        wire.send_request(3, "test/inspectBuildPrompt", Value::Null)
            .await;
        let restarted = wire.response(3).await;
        assert_eq!(restarted["result"]["asked"], 0);
        assert!(
            restarted["result"]["watch_generation"].as_u64()
                > held["result"]["watch_generation"].as_u64()
        );
        release.send(()).unwrap();
        let prompt = wire
            .until(|message| {
                message["method"] == "window/showMessageRequest"
                    && message["params"]["message"]
                        == "build.gradle.kts changed. Sync the project model?"
            })
            .await;
        wire.send(json!({"jsonrpc": "2.0", "id": prompt["id"], "result": null}))
            .await;
        // The held disk request has no watch-generation dependency, unlike
        // the build notification, so its response still succeeds.
        assert_eq!(wire.response(1).await["result"], Value::Null);
        let mut id = 3;
        let initial = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
            result["pending"] == 0 && result["member"] == true
        })
        .await;
        assert_eq!(initial["asked"], 1);
        assert_eq!(initial["effects"], 1);
        wire.notify(
            "workspace/didChangeWatchedFiles",
            json!({
                "changes": [{"uri": crate::uri::from_path(&path).0, "type": 2}]
            }),
        )
        .await;
        let duplicate = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
            result["pending"] == 0 && result["checks"].as_u64() > initial["checks"].as_u64()
        })
        .await;
        assert_eq!(duplicate["effects"], 1);
        std::fs::remove_file(&path).unwrap();
        wire.notify(
            "workspace/didChangeWatchedFiles",
            json!({
                "changes": [{"uri": crate::uri::from_path(&path).0, "type": 3}]
            }),
        )
        .await;
        let deletion = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
            result["pending"] == 0 && result["member"] == false && result["effects"] == 2
        })
        .await;
        assert_eq!(deletion["asked"], 0);
        std::fs::write(&path, [0xff]).unwrap();
        wire.notify(
            "workspace/didChangeWatchedFiles",
            json!({
                "changes": [{"uri": crate::uri::from_path(&path).0, "type": 1}]
            }),
        )
        .await;
        let recreation = inspect_until(&mut wire, &mut id, "test/inspectBuildPrompt", |result| {
            result["pending"] == 0 && result["member"] == true && result["effects"] == 3
        })
        .await;
        assert_eq!(recreation["asked"], 1);
        wire.notify(
            "workspace/didChangeWorkspaceFolders",
            json!({
                "event": {"added": [], "removed": [{
                    "uri": crate::uri::from_path(dir.path()).0, "name": "workspace"
                }]}
            }),
        )
        .await;
        id += 1;
        wire.send_request(id, "test/inspectBuildPrompt", Value::Null)
            .await;
        let removed = wire.response(id).await;
        assert_eq!(removed["result"]["asked"], 0);
        assert_eq!(removed["result"]["pending"], 0);
    }

    /// A named input outside its folder belongs to the build that uses it,
    /// even when the path's name is no conventional descriptor.
    #[test]
    fn build_prompt_uses_discovery_for_external_named_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let path = dir.path().join("company.xml");
        std::fs::write(&path, "<project/>").unwrap();
        std::fs::write(
            root.join("pom.xml"),
            "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
        )
        .unwrap();
        let inputs = discover(&root);
        let physical = build_input_path(&path);
        assert!(inputs.contains_file(&physical));
        let roots = [(root.clone(), Some(inputs.clone()))];
        assert_eq!(owner(&roots, &path, &physical).unwrap().0, root);
        let mut prompts = BuildPrompts::default();
        let digest = hash_build_input(&path);
        assert!(observe(&mut prompts, &root, &path, &inputs, digest.clone()));
        let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        // Removing the reference retires membership even though the
        // external file still exists and has exactly the same bytes.
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        let unreferenced = discover(&root);
        assert!(!unreferenced.contains_file(&physical));
        prompts.reconcile(&root, Some(&inputs), &unreferenced);
        assert!(prompts.asked.is_empty());
        let stale = observation(&root, &path, &inputs, digest);
        assert!(!prompts.observe(late, &stale, Some(&unreferenced)));
        prompts.finish(late);
        assert!(prompts.retired.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn build_prompt_deduplicates_physical_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let alias = dir.path().join("alias");
        std::fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let path = root.join("pom.xml");
        std::fs::write(&path, "<project/>").unwrap();
        let inputs = discover(&alias);
        let mut prompts = BuildPrompts::default();
        assert!(observe(
            &mut prompts,
            &alias,
            &path,
            &inputs,
            hash_build_input(&path)
        ));
        let other = alias.join("pom.xml");
        assert!(!observe(
            &mut prompts,
            &alias,
            &other,
            &inputs,
            hash_build_input(&other)
        ));
        assert_eq!(prompts.asked.len(), 1);

        // A linked directory outside the discovered build tree is not a
        // build input merely because a conventional name is below it.
        let unrelated = dir.path().join("unrelated");
        std::fs::create_dir(&unrelated).unwrap();
        std::fs::write(unrelated.join("pom.xml"), "<project/>").unwrap();
        std::os::unix::fs::symlink(&unrelated, root.join("linked")).unwrap();
        let linked = root.join("linked/pom.xml");
        let roots = [(alias, Some(discover(&root)))];
        assert!(owner(&roots, &linked, &build_input_path(&linked)).is_none());
    }
}
