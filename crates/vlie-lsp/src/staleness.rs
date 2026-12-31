// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether each workspace folder's model is stale (REQ-1132). The verdict
//! reads and hashes the folder's build files, so it runs off the main loop,
//! when the workspace is indexed, a build input or the model changes, or a
//! sync ends. It runs no build, so an untrusted folder gets it too.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project::BuildInputs;

use crate::disk_sync::is_build_file;
use crate::router::Router;
use crate::server::ServerState;

/// What the server knows about each folder's model.
#[derive(Debug, Default)]
pub(crate) struct Staleness {
    folders: FxHashMap<PathBuf, Folder>,
    /// The latest check of each folder, so an earlier one's verdict is
    /// dropped.
    latest: FxHashMap<PathBuf, u64>,
    next: u64,
}

/// The verdict of one folder's check.
#[derive(Debug)]
struct Folder {
    /// The files the folder's diagnostic goes on, none when its model isn't
    /// stale.
    anchors: Vec<PathBuf>,
    /// Where a change can alter the verdict from.
    inputs: Arc<BuildInputs>,
}

/// The verdicts of one check.
struct Checked {
    generation: u64,
    watch_generation: u64,
    folders: Vec<(PathBuf, Folder)>,
}

/// Check the models of the folders at `roots` again.
pub(crate) fn refresh(state: &mut ServerState, roots: Vec<PathBuf>) {
    if roots.is_empty() {
        return;
    }
    let watch_generation = state.workspace.watch.generation();
    let staleness = &mut state.workspace.staleness;
    staleness.next += 1;
    let generation = staleness.next;
    for root in &roots {
        staleness.latest.insert(root.clone(), generation);
    }
    crate::executor::spawn_disk_job(
        state,
        "model freshness",
        move || Checked {
            generation,
            watch_generation,
            folders: roots.into_iter().map(check).collect(),
        },
        // The failure is logged, and the last verdict stands.
        move |_| Checked {
            generation,
            watch_generation,
            folders: Vec::new(),
        },
    );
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
    crate::executor::on_each_job::<Checked>(router, install_checked);
}

fn install_checked(state: &mut ServerState, checked: Checked) {
    if checked.watch_generation != state.workspace.watch.generation() {
        return;
    }
    let staleness = &mut state.workspace.staleness;
    for (root, folder) in checked.folders {
        if staleness.latest.get(&root) == Some(&checked.generation) {
            staleness.folders.insert(root, folder);
        }
    }
    let roots: FxHashSet<&Path> = state.roots.iter().map(PathBuf::as_path).collect();
    staleness
        .folders
        .retain(|root, _| roots.contains(root.as_path()));
    staleness
        .latest
        .retain(|root, _| roots.contains(root.as_path()));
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
    use super::*;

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

    /// A check that began in a superseded watch generation cannot update
    /// the build coverage of the newly installed workspace.
    #[tokio::test]
    async fn watch_coverage_superseded_freshness_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().to_path_buf();
        let mut state = ServerState::for_test();
        state.roots = vec![root.clone()];
        state.workspace.staleness.latest.insert(root.clone(), 1);
        let checked = Checked {
            generation: 1,
            watch_generation: state.workspace.watch.generation(),
            folders: vec![check(root)],
        };
        state.workspace.watch.invalidate();
        install_checked(&mut state, checked);
        assert!(state.workspace.staleness.folders.is_empty());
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
