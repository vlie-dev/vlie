// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_project_model::model::{PROJECT_CONFIG_VERSION, ProjectConfig};
use vlie_project_model::path_map::{PathMap, SessionPaths};

#[test]
fn maps_container_model_classpath_resolves() {
    let workspace = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let client_root = if cfg!(windows) {
        r"C:\workspace"
    } else {
        "/workspace"
    };
    let client_cache = if cfg!(windows) { r"C:\cache" } else { "/cache" };
    let map = PathMap::new(&[
        format!("{client_root}:{}", workspace.path().display()),
        format!("{client_cache}:{}", cache.path().display()),
    ])
    .unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let library = cache.path().canonicalize().unwrap();
    let session = SessionPaths::attach(
        map,
        PathBuf::from(client_root),
        Path::new("."),
        std::slice::from_ref(&root),
        std::slice::from_ref(&library),
    )
    .unwrap();
    let jar = library.join("example.jar");
    std::fs::write(&jar, b"archive").unwrap();
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [{"id": "app", "source_roots": [{"path": format!("{client_root}/src"), "kind": "main", "language": "java"}], "dependencies": [{"id": "example:example:1", "group": "example", "artifact": "example", "version": "1", "scope": "compile", "path": format!("{client_cache}/example.jar")}]}]
    }))
    .unwrap();
    let translated_jar = session
        .model_target(&root, Path::new(&model.modules[0].dependencies[0].path))
        .unwrap();
    model.modules[0].dependencies[0].path = translated_jar.to_string_lossy().into_owned();
    let resolved = vlie_sync_core::resolve_classpath(&model);
    assert_eq!(resolved.jars[0].path, jar);
}
