// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether each workspace folder's model is stale (REQ-1132). The verdict
//! reads and hashes the folder's build files, so it is a disk-only job that
//! holds no snapshot, started when the workspace is indexed, a build input or
//! the model changes, or a sync ends. It runs no build, so an untrusted
//! folder gets it too.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_lsp::ErrorCode;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project::BuildInputs;

use crate::disk_sync::is_build_file;
use crate::router::Router;
use crate::server::ServerState;

/// What the server knows about each folder's model.
#[derive(Default)]
pub(crate) struct Staleness {
    folders: FxHashMap<PathBuf, Folder>,
    /// The latest check of each folder, so an earlier one's verdict is
    /// dropped.
    latest: FxHashMap<PathBuf, u64>,
    next: u64,
    /// Runs on a check's worker once it has read the disk, so a test can
    /// change the server while the check is running.
    #[cfg(test)]
    running: Option<Running>,
}

#[cfg(test)]
type Running = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
impl Staleness {
    /// How many checks have started.
    pub(crate) fn started(&self) -> u64 {
        self.next
    }
}

impl Staleness {
    /// The latest build-input discovery for this folder, if installed.
    pub(crate) fn inputs(&self, root: &Path) -> Option<&Arc<BuildInputs>> {
        self.folders.get(root).map(|folder| &folder.inputs)
    }

    /// Forget discovery and generations when folders leave the workspace.
    pub(crate) fn retain_roots(&mut self, roots: &[PathBuf]) {
        let roots: FxHashSet<&Path> = roots.iter().map(PathBuf::as_path).collect();
        self.folders
            .retain(|root, _| roots.contains(root.as_path()));
        self.latest.retain(|root, _| roots.contains(root.as_path()));
    }

    /// Check the reported name and its spelling under the physical root.
    /// Both use the installed discovery, without consulting disk.
    pub(crate) fn allows_file(&self, root: &Path, path: &Path) -> bool {
        self.folders.get(root).is_some_and(|folder| {
            folder.inputs.allows_file(path)
                || path.strip_prefix(root).is_ok_and(|relative| {
                    folder
                        .inputs
                        .allows_file(&folder.physical_root.join(relative))
                })
        })
    }
}

/// The verdict of one folder's check.
#[derive(Debug)]
struct Folder {
    physical_root: PathBuf,
    /// The files the folder's diagnostic goes on, none when its model isn't
    /// stale.
    anchors: Vec<PathBuf>,
    /// Where a change can alter the verdict from.
    inputs: Arc<BuildInputs>,
}

/// A check whose verdicts were refused, because the session, its folders,
/// their trust or the watch generation changed while it ran.
struct Refused {
    generation: u64,
    roots: Vec<PathBuf>,
}

/// Check the models of the folders at `roots` again.
pub(crate) fn refresh(state: &mut ServerState, roots: Vec<PathBuf>) {
    if roots.is_empty() {
        return;
    }
    let staleness = &mut state.workspace.staleness;
    staleness.next += 1;
    let generation = staleness.next;
    for root in &roots {
        staleness.latest.insert(root.clone(), generation);
    }
    #[cfg(test)]
    let running = staleness.running.clone();
    let checking = roots.clone();
    let checked = crate::executor::on_disk(
        state,
        &roots,
        move || {
            let folders: Vec<_> = checking.into_iter().map(check).collect();
            #[cfg(test)]
            if let Some(running) = running {
                running();
            }
            folders
        },
        move |state, folders| {
            install_checked(state, generation, folders);
            Ok(())
        },
    );
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        let Err(error) = checked.await else {
            return;
        };
        if error.code == ErrorCode::CONTENT_MODIFIED {
            // A closed connection has no folders left to check.
            let _ = client.emit(Refused { generation, roots });
        } else {
            // The last verdict stands.
            let message = format!("the model freshness check failed: {}", error.message);
            crate::window::log_error(&client, message);
        }
    });
}

/// Check again the folders of a refused check that are still open and have no
/// later check: what refused it need not have started one.
fn check_refused(state: &mut ServerState, refused: Refused) {
    if state.shutting_down {
        return;
    }
    let mut roots = refused.roots;
    roots.retain(|root| {
        state.workspace.staleness.latest.get(root) == Some(&refused.generation)
            && state.roots.contains(root)
    });
    refresh(state, roots);
}

/// Check the folders that any of `paths`, written, created or removed, is a
/// build input of. A file can be an input of several folders.
pub(crate) fn changed<'a>(state: &mut ServerState, paths: impl IntoIterator<Item = &'a Path>) {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut selected = FxHashSet::default();
    for path in paths {
        for root in &state.roots {
            if selected.contains(root.as_path()) {
                continue;
            }
            let affected = match state.workspace.staleness.folders.get(root) {
                Some(folder) => folder.inputs.affected_by(path),
                // Its inputs are not known yet.
                None => path.starts_with(root),
            };
            if affected {
                selected.insert(root.as_path());
                roots.push(root.clone());
            }
        }
        if selected.len() == state.roots.len() {
            break;
        }
    }
    refresh(state, roots);
}

fn check(root: PathBuf) -> (PathBuf, Folder) {
    // A folder without a model that loads has no last sync to be stale
    // against.
    let model = vlie_project::load_project_config(&root).ok().flatten();
    let (freshness, inputs) = vlie_project::check_model(&root, model.as_ref());
    let folder = Folder {
        physical_root: vlie_project::build_input_path(&root),
        anchors: vlie_project::stale_anchors(&root, freshness.changed())
            .iter()
            .map(|path| vlie_vfs::Vfs::canonical_path(path))
            .collect(),
        inputs: Arc::new(inputs),
    };
    (root, folder)
}

/// Whether `path` is named as a file a sync conventionally reads, or is the
/// model a sync publishes. A sync also reads files of other names, which the
/// folders' [`BuildInputs`] name.
pub(crate) fn is_conventional_input(path: &Path) -> bool {
    is_published_model(path)
        || is_build_file(path)
        || path
            .components()
            .any(|component| component.as_os_str() == "buildSrc")
}

/// Whether `path` is a folder's `.vlie/project.json`.
pub(crate) fn is_published_model(path: &Path) -> bool {
    path.ends_with(".vlie/project.json")
}

/// Register the handler of the checks' verdicts.
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<Refused>(|state, refused| {
        check_refused(state, refused);
        ControlFlow::Continue(())
    });
}

fn install_checked(state: &mut ServerState, generation: u64, folders: Vec<(PathBuf, Folder)>) {
    let staleness = &mut state.workspace.staleness;
    for (root, folder) in folders {
        if state.roots.contains(&root) && staleness.latest.get(&root) == Some(&generation) {
            let previous = staleness.folders.insert(root.clone(), folder);
            state.workspace.build_prompts.reconcile(
                &root,
                previous.as_ref().map(|folder| folder.inputs.as_ref()),
                staleness.folders[&root].inputs.as_ref(),
            );
        }
    }
    staleness.retain_roots(&state.roots);
    let stale = staleness
        .folders
        .values()
        .flat_map(|folder| folder.anchors.iter().cloned())
        .collect();
    let inputs = staleness
        .folders
        .values()
        .map(|folder| folder.inputs.clone())
        .collect();
    crate::delivery::staleness_changed(state, stale);
    // A file that was not watched yet may have changed since it was read.
    if crate::watch::watch_inputs(state, inputs) {
        refresh(state, state.roots.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gen_lsp_types::{
        LspNotificationMethod, LspRequestMethod, MessageDirection, Notification, Request,
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::guard::tests::Wire;

    /// Stale-model anchors use the same physical path identity as source
    /// files, even when the editor opened its workspace through a symlink.
    #[cfg(unix)]
    #[test]
    fn stale_model_anchors_use_physical_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        let model = root.join(".vlie/project.json");
        std::fs::write(
            &model,
            r#"{"version": 3, "build_system": "gradle", "modules": [
                {"id": ":app", "path": ".", "source_roots": []}]}"#,
        )
        .unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let (_, folder) = check(alias);
        assert_eq!(folder.anchors, [vlie_vfs::Vfs::canonical_path(&model)]);
    }

    /// What the server shows of its verdicts while a test holds a check.
    enum Inspect {}
    impl Request for Inspect {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/inspect");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Start a check of every folder that waits to be released, or apply the
    /// change named by the parameter. A notification, as what starts a check
    /// in the server is no request.
    enum Change {}
    impl Notification for Change {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> = LspNotificationMethod::Custom("test/change");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    type Release = std::sync::mpsc::Sender<()>;

    /// Hold every check that runs once it has read the disk, and send the
    /// test what releases it.
    fn hold(state: &mut ServerState) -> tokio::sync::mpsc::UnboundedReceiver<Release> {
        let (entered, running) = tokio::sync::mpsc::unbounded_channel();
        state.workspace.staleness.running = Some(Arc::new(move || {
            let (release, released) = std::sync::mpsc::channel();
            if entered.send(release).is_ok() {
                let _ = released.recv();
            }
        }));
        running
    }

    /// What the server shows of its freshness checks, folders by name.
    #[derive(Debug, Default, serde::Deserialize)]
    struct Shown {
        /// The folders that have a verdict.
        folders: Vec<String>,
        /// The folders whose model carries the stale-model diagnostic.
        stale: Vec<String>,
        snapshots: u64,
    }

    fn folder_name(root: &Path) -> Option<String> {
        root.file_name()?.to_str().map(str::to_owned)
    }

    async fn inspect(wire: &mut Wire, id: &mut i64) -> Shown {
        *id += 1;
        wire.send_request(*id, "test/inspect", Value::Null).await;
        serde_json::from_value(wire.response(*id).await["result"].clone()).unwrap()
    }

    /// Wait until the folders named `expected`, and no others, have a verdict
    /// and a diagnostic, releasing each check that `running` holds.
    async fn settle(
        wire: &mut Wire,
        id: &mut i64,
        mut running: Option<&mut tokio::sync::mpsc::UnboundedReceiver<Release>>,
        expected: &[&str],
        change: &str,
    ) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            while let Some(release) = running.as_mut().and_then(|held| held.try_recv().ok()) {
                release.send(()).unwrap();
            }
            let shown = inspect(wire, id).await;
            if shown.folders == expected && shown.stale == expected {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{change}: waiting for {expected:?}, the server shows {shown:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// REQ-1305, REQ-1132: a running freshness check holds no snapshot, and
    /// its verdict is dropped when a folder of it is removed or the folder,
    /// trust or watch generation changes. The folders still open are checked
    /// again.
    #[tokio::test]
    async fn a_running_check_is_dropped_once_its_origin_changes() {
        for change in ["remove", "folders", "untrust", "watch"] {
            let dir = tempfile::tempdir().unwrap();
            let folders = ["kept", "gone"].map(|name| {
                let root = dir.path().join(name);
                std::fs::create_dir_all(root.join(".vlie")).unwrap();
                std::fs::write(
                    root.join(".vlie/project.json"),
                    r#"{"version": 3, "build_system": "gradle", "modules": []}"#,
                )
                .unwrap();
                json!({"uri": crate::uri::from_path(&root).0, "name": name})
            });
            let (armed, arming) = tokio::sync::oneshot::channel();
            let armed = parking_lot::Mutex::new(Some(armed));
            // Holds the scan of the reload a removal starts, which would
            // otherwise start a check of its own.
            let scan = crate::server::ScanHold::new();
            let held_scan = scan.clone();
            // Room for the held scan and a check beside it.
            let scheduler = vlie_common::scheduler::Scheduler::new(4, 3).unwrap();
            let mut wire = Wire::serve_with_scheduler(scheduler, move |router| {
                router
                    .notification::<Change>(move |state, change| {
                        match change.as_str() {
                            Some("check") => {
                                let running = hold(state);
                                let _ = armed.lock().take().unwrap().send(running);
                                state.workspace.staleness.folders.clear();
                                crate::delivery::staleness_changed(state, BTreeSet::new());
                                refresh(state, state.roots.clone());
                            }
                            Some("hold scan") => state.set_scan_hold(held_scan.clone()),
                            Some("folders") => state.folder_generation += 1,
                            Some("untrust") => {
                                state.client_trust = vlie_project::TrustPolicy::ClientUntrusted;
                            }
                            _ => state.workspace.watch.invalidate(),
                        }
                        ControlFlow::Continue(())
                    })
                    .request::<Inspect, _>(|state, _| {
                        let mut folders: Vec<_> = state
                            .workspace
                            .staleness
                            .folders
                            .keys()
                            .filter_map(|root| folder_name(root))
                            .collect();
                        folders.sort();
                        let stale: Vec<_> = state
                            .delivery
                            .stale()
                            .iter()
                            .filter_map(|model| folder_name(model.parent()?.parent()?))
                            .collect();
                        std::future::ready(Ok(json!({
                            "folders": folders,
                            "stale": stale,
                            "snapshots": state.workspace.db.outstanding_snapshots(),
                        })))
                    });
            });
            wire.initialize_ready(json!({
                "workspaceFolders": folders,
                "capabilities": {},
                "initializationOptions": {"trusted": true},
                "trace": "messages"
            }))
            .await;
            wire.wait_for_usage_collection().await;
            let mut id = 1;
            let both = ["gone", "kept"];
            settle(&mut wire, &mut id, None, &both, change).await;

            wire.notify("test/change", json!("check")).await;
            let mut running = arming.await.unwrap();
            let first = next(&mut running, change).await;
            let shown = inspect(&mut wire, &mut id).await;
            assert_eq!(shown.snapshots, 0, "{change}: {shown:?}");
            assert!(shown.folders.is_empty(), "{change}: {shown:?}");
            if change == "remove" {
                wire.notify("test/change", json!("hold scan")).await;
                wire.notify(
                    "workspace/didChangeWorkspaceFolders",
                    json!({"event": {"added": [], "removed": [folders[1]]}}),
                )
                .await;
            } else {
                wire.notify("test/change", json!(change)).await;
            }
            let shown = inspect(&mut wire, &mut id).await;
            assert!(shown.folders.is_empty(), "{change}: {shown:?}");
            first.send(()).unwrap();
            // Only refusing the first check starts this one, a removal's
            // reload being held, and it is held before it delivers.
            let second = next(&mut running, change).await;
            let shown = inspect(&mut wire, &mut id).await;
            assert!(shown.folders.is_empty(), "{change}: {shown:?}");
            assert!(shown.stale.is_empty(), "{change}: {shown:?}");
            second.send(()).unwrap();
            scan.release();
            // An untrusted folder keeps its diagnostic, a removed one has none.
            let open: &[&str] = if change == "remove" { &["kept"] } else { &both };
            settle(&mut wire, &mut id, Some(&mut running), open, change).await;
        }
    }

    /// The release of the next check to be held.
    async fn next(
        running: &mut tokio::sync::mpsc::UnboundedReceiver<Release>,
        change: &str,
    ) -> Release {
        tokio::time::timeout(std::time::Duration::from_secs(60), running.recv())
            .await
            .unwrap_or_else(|_| panic!("{change}: no check runs"))
            .expect("the server holds checks")
    }

    /// REQ-1132: the files a sync conventionally reads and the model it
    /// writes are told apart from sources.
    #[test]
    fn conventional_inputs_are_told_apart_from_sources() {
        for input in [
            "/w/pom.xml",
            "/w/app/build.gradle",
            "/w/gradle/conventions.gradle",
            "/w/gradle/libs.versions.toml",
            "/w/gradle.properties",
            "/w/.mvn/maven.config",
            "/w/buildSrc/src/main/java/Plugin.java",
            "/w/.vlie/project.json",
        ] {
            assert!(is_conventional_input(Path::new(input)), "{input}");
        }
        for pattern in BuildInputs::name_patterns() {
            let input = format!("/w/app/{}", pattern.replace('*', "x"));
            assert!(is_conventional_input(Path::new(&input)), "{input}");
        }
        for other in ["/w/src/App.java", "/w/src/App.kts", "/w/project.json"] {
            assert!(!is_conventional_input(Path::new(other)), "{other}");
        }
    }
}
