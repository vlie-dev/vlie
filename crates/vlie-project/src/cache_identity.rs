// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fingerprint of the model used to populate workspace indexes.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use xxhash_rust::xxh3::xxh3_64;

use crate::{
    ConventionModel, ProjectConfig, WorktreeLocation, detect_project, load_from,
    load_project_config,
};

/// What stands for the worktree's directory in a fingerprinted model. No path
/// holds a NUL, so the marker never equals a path the model names.
const WORKTREE_MARKER: &str = "\0";

/// Fingerprint the loaded model, convention roots, compilation toolchains,
/// and configured language versions independently of sync freshness and reporting metadata.
///
/// A path in the model counts relative to the worktree that holds `root`, so
/// sibling worktrees with one model have one fingerprint.
pub fn workspace_model_fingerprint(
    root: &Path,
    model: Option<&ProjectConfig>,
    conventions: Option<&ConventionModel>,
) -> u64 {
    let spellings = worktree_spellings(root);
    let incomplete_compilations: BTreeSet<(String, String)> = model
        .map(|m| m.incomplete_compilations().into_iter().collect())
        .unwrap_or_default();
    let mut model = model.cloned();
    if let Some(model) = &mut model {
        model.synced_at = None;
        model.build_files = None;
        // Keep normalized failed nested build paths (without volatile tool
        // error text) because bootstrap marks outer modules under a failed
        // nested build as classpath-incomplete.
        let nested_paths = model.failed_nested_build_paths();
        model.failed_builds = nested_paths
            .into_iter()
            .map(|path| crate::FailedBuild {
                path,
                error: String::new(),
                unresolved_only: false,
                downloads: Vec::new(),
            })
            .collect();
    }
    let mut portable = serde_json::to_value(&model).unwrap_or_default();
    relocate(&mut portable, &spellings);
    let model_bytes = serde_json::to_vec(&portable).unwrap_or_default();
    let mut conventions = conventions.cloned();
    if let Some(model) = &mut conventions {
        // The convention detector enumerates sibling modules in filesystem
        // order. Normalize their paths and order for cache identity.
        // A module outside the root, as a build includes one beside it, is
        // still at a place in the worktree.
        let below = |path: &Path| match path.strip_prefix(&model.root) {
            Ok(path) => path.to_path_buf(),
            Err(_) => relocated_path(path, &spellings),
        };
        for module in &mut model.modules {
            for source in &mut module.source_roots {
                source.path = below(&source.path);
            }
            module.path = below(&module.path);
        }
        model.root.clear();
        model
            .modules
            .sort_by(|left, right| left.path.cmp(&right.path));
    }
    let homes: BTreeSet<_> = model
        .iter()
        .flat_map(|model| &model.modules)
        .flat_map(|module| &module.compilations)
        .filter_map(|compilation| compilation.java_home.as_deref())
        .collect();
    let releases: Vec<_> = homes
        .into_iter()
        .map(|home| jdk_identity(Path::new(home)))
        .collect();
    let config = load_from(root).unwrap_or_default().project;
    let model = xxh3_64(&model_bytes);
    xxh3_64(
        format!("{model:016x}:{incomplete_compilations:?}:{conventions:?}:{releases:?}:{config:?}")
            .as_bytes(),
    )
}

/// Each way the model may spell a directory of the worktree holding `root`,
/// with what replaces it: the worktree's canonical directory, and `root` as
/// the caller wrote it where a symbolic link makes that differ.
fn worktree_spellings(root: &Path) -> Vec<(String, String)> {
    let worktree = WorktreeLocation::of(root).directory;
    let mut spellings = vec![(
        worktree.to_string_lossy().into_owned(),
        WORKTREE_MARKER.to_owned(),
    )];
    if let Ok(canonical) = root.canonicalize()
        && canonical != root
        && let Ok(below) = canonical.strip_prefix(&worktree)
    {
        let marker = Path::new(WORKTREE_MARKER).join(below);
        spellings.push((
            root.to_string_lossy().into_owned(),
            marker.to_string_lossy().trim_end_matches('/').to_owned(),
        ));
    }
    // Longest prefix first so a symlink located inside the worktree matches
    // before the shorter enclosing worktree root.
    spellings.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.len()));
    spellings
}

/// `text` with each directory of `spellings` replaced by its marker.
fn relocated<'a>(text: &'a str, spellings: &[(String, String)]) -> Cow<'a, str> {
    let mut text = Cow::Borrowed(text);
    for (directory, marker) in spellings {
        if let Cow::Owned(replaced) = vlie_common::replace_root(&text, directory, marker) {
            text = Cow::Owned(replaced);
        }
    }
    text
}

/// [`relocated`] of a path. One that isn't Unicode keeps naming its checkout.
fn relocated_path(path: &Path, spellings: &[(String, String)]) -> PathBuf {
    match path.to_str().map(|text| relocated(text, spellings)) {
        Some(Cow::Owned(replaced)) => PathBuf::from(replaced),
        _ => path.to_path_buf(),
    }
}

/// Replace each directory of `spellings` in every string of `value`, which
/// holds each path as it is, before any escape.
fn relocate(value: &mut serde_json::Value, spellings: &[(String, String)]) {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            serde_json::Value::String(text) => {
                if let Cow::Owned(replaced) = relocated(text, spellings) {
                    *text = replaced;
                }
            }
            serde_json::Value::Array(items) => pending.extend(items),
            serde_json::Value::Object(fields) => pending.extend(fields.values_mut()),
            _ => {}
        }
    }
}

/// Read the model fingerprint for callers that have not scanned the workspace.
pub fn load_workspace_model_fingerprint(root: &Path) -> u64 {
    let model = load_project_config(root).ok().flatten();
    let conventions = detect_project(root);
    workspace_model_fingerprint(root, model.as_ref(), conventions.as_ref())
}

/// Identify a JDK by feature and release-file digest.
pub fn jdk_identity(home: &Path) -> (Option<u32>, Option<u64>) {
    let feature = vlie_common::jdk_feature_version(home);
    let release = crate::regular_file::read(&home.join("release"))
        .ok()
        .map(|bytes| xxh3_64(&bytes));
    (feature, release)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fingerprint of a workspace at `root` synced with one module, whose
    /// source root is `sources` below it, and with one archive at `jar`.
    fn synced(root: &Path, sources: &str, jar: &str) -> u64 {
        let model = serde_json::json!({
            "version": 2,
            "synced_at": root.to_string_lossy(),
            "jar_pool": [{"id": "a", "group": "g", "artifact": "a", "version": "1", "path": jar}],
            "modules": [{
                "id": ":app",
                "source_roots": [{"path": root.join(sources), "kind": "source"}],
                "compilations": [{
                    "name": "main",
                    "source_roots": [root.join(sources)],
                    "scopes": ["compile"],
                }],
            }],
        });
        let model: ProjectConfig = serde_json::from_value(model).unwrap();
        workspace_model_fingerprint(root, Some(&model), None)
    }

    /// REQ-6223: a build tool writes absolute paths into the model, which
    /// differ between two checkouts of one project and leave its fingerprint
    /// alone, while a path below or outside the checkout that differs counts.
    #[test]
    fn the_fingerprint_does_not_depend_on_where_the_checkout_is() {
        let dir = tempfile::tempdir().unwrap();
        let [main, sibling] = ["main", "main-sibling"].map(|name| dir.path().join(name));
        for root in [&main, &sibling] {
            std::fs::create_dir(root).unwrap();
        }
        let first = synced(&main, "app/src", "/m2/a.jar");
        assert_eq!(first, synced(&sibling, "app/src", "/m2/a.jar"));
        assert_ne!(first, synced(&main, "app/java", "/m2/a.jar"));
        assert_ne!(first, synced(&main, "app/src", "/m2/b.jar"));
    }

    /// A project whose build includes a module beside it, found by
    /// convention, has one fingerprint in both checkouts.
    #[test]
    fn a_convention_module_outside_the_root_counts_from_the_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let of = |name: &str, included: &str| {
            let worktree = dir.path().canonicalize().unwrap().join(name);
            let root = worktree.join("build");
            std::fs::create_dir_all(&root).unwrap();
            for part in [".git/objects", ".git/refs"] {
                std::fs::create_dir_all(worktree.join(part)).unwrap();
            }
            std::fs::write(worktree.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
            let mut module = crate::ConventionModule::single(&root);
            module.path = worktree.join(included);
            let conventions = ConventionModel {
                root: root.clone(),
                build_system: crate::detector::DetectedBuildSystem::Gradle,
                modules: vec![module],
            };
            workspace_model_fingerprint(&root, None, Some(&conventions))
        };
        let main = of("main", "library");
        assert_eq!(main, of("sibling", "library"));
        assert_ne!(main, of("main", "other"));
    }

    /// Two Windows checkouts, whose canonical directory has the verbatim
    /// prefix and whose build tool writes neither it nor one separator, give
    /// one model.
    #[test]
    fn a_model_of_a_windows_checkout_holds_no_directory_of_it() {
        let model = |root: &str| {
            let mut value = serde_json::json!({
                "source": format!(r"{root}\app\src"),
                "java_output": format!("{}/app/build", root.replace('\\', "/")),
                "args": ["-d", format!(r"{root}\out;C:\m2\a.jar")],
            });
            let canonical = format!(r"\\?\{root}");
            relocate(&mut value, &[(canonical, WORKTREE_MARKER.to_owned())]);
            value
        };
        let main = model(r"C:\w\main");
        assert_eq!(main, model(r"c:\w\main-sibling"));
        assert_eq!(main["source"], "\0\\app\\src");
        assert_eq!(main["args"][1], "\0\\out;C:\\m2\\a.jar");
    }

    /// A workspace opened through a symbolic link is the same checkout.
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_checkout_gives_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main");
        std::fs::create_dir(&main).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&main, &link).unwrap();
        let direct = synced(&main, "src", "/m2/a.jar");
        assert_eq!(direct, synced(&link, "src", "/m2/a.jar"));
    }

    /// Failed nested build paths and per-compilation `classpath_incomplete`
    /// change bootstrap's `ClasspathCompleteness` set, so they change the
    /// workspace fingerprint, while volatile tool error text, order of failed
    /// nested builds, and root/unresolved-only entries do not.
    #[test]
    fn failed_nested_builds_and_classpath_incomplete_affect_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let model_with = |incomplete: bool, failed_builds: serde_json::Value| -> u64 {
            let model: ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": 2,
                "failed_builds": failed_builds,
                "modules": [{
                    "id": ":app",
                    "path": "app",
                    "source_roots": [{"path": "app/src", "kind": "source"}],
                    "compilations": [{
                        "name": "main",
                        "source_roots": ["app/src"],
                        "scopes": ["compile"],
                        "classpath_incomplete": incomplete,
                    }],
                }],
            }))
            .unwrap();
            workspace_model_fingerprint(root, Some(&model), None)
        };

        let clean = model_with(false, serde_json::json!([]));
        let legacy_unresolved = model_with(
            false,
            serde_json::json!([
                {"path": ".", "error": "module :app: 1 unresolved dependency: org.x:y:1 (main)", "unresolved_only": true}
            ]),
        );
        assert_ne!(
            clean, legacy_unresolved,
            "legacy unresolved_only models infer classpath_incomplete and must change the fingerprint"
        );

        let incomplete = model_with(true, serde_json::json!([]));
        assert_ne!(clean, incomplete);
        let incomplete_with_unresolved_msg = model_with(
            true,
            serde_json::json!([
                {"path": ".", "error": "module :app: 1 unresolved dependency: org.x:y:1 (main: transient text)", "unresolved_only": true}
            ]),
        );
        assert_eq!(
            incomplete, incomplete_with_unresolved_msg,
            "volatile unresolved_only error text must not churn the fingerprint when flags are explicit"
        );

        let nested_a = model_with(
            false,
            serde_json::json!([
                {"path": "nested/b", "error": "boom 1", "unresolved_only": false},
                {"path": "nested/a", "error": "boom 2", "unresolved_only": false}
            ]),
        );
        let nested_reordered = model_with(
            false,
            serde_json::json!([
                {"path": "nested/a", "error": "different transient message", "unresolved_only": false},
                {"path": "nested/b", "error": "another transient message", "unresolved_only": false}
            ]),
        );
        assert_ne!(clean, nested_a);
        assert_eq!(nested_a, nested_reordered);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_inside_worktree_produces_same_fingerprint_as_canonical_root() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let sub = repo.join("sub/deep");
        std::fs::create_dir_all(repo.join(".git/objects")).unwrap();
        std::fs::create_dir_all(repo.join(".git/refs")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(&sub).unwrap();
        // A symlink inside `repo` whose target is `repo/sub/deep`: the shorter
        // spelling (`repo/link`) is not a prefix of `repo/sub/deep`, whereas
        // placing a symlink at `repo/sub/deep/alias` -> `repo` makes the
        // canonical spelling a strict prefix of the symlink spelling so
        // descending-length ordering is required when relocating model paths.
        let alias = sub.join("alias");
        std::os::unix::fs::symlink(&repo, &alias).unwrap();

        let spellings = worktree_spellings(&alias);
        let longest_first = spellings
            .windows(2)
            .all(|pair| pair[0].0.len() >= pair[1].0.len());
        assert!(
            longest_first,
            "spellings must be longest-first: {spellings:?}"
        );

        let model_via_canonical = serde_json::json!({
            "source": repo.canonicalize().unwrap().join("app/src").display().to_string(),
        });
        let model_via_alias = serde_json::json!({
            "source": alias.join("app/src").display().to_string(),
        });
        let mut a = model_via_canonical;
        let mut b = model_via_alias;
        relocate(&mut a, &spellings);
        relocate(&mut b, &spellings);
        assert_eq!(a, b);
        assert_eq!(a["source"], format!("{WORKTREE_MARKER}/app/src"));
    }
}
