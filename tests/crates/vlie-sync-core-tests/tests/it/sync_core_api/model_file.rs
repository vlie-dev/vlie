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

#[test]
fn publication_maps_invalid_model_and_filesystem_errors() {
    use vlie_sync_core::SyncError;
    use vlie_sync_core::model_file::{
        discard_project_config, load_project_config, write_project_config, write_synced,
    };

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [],
        "working_set": ["app"],
    }))
    .unwrap();
    write_project_config(root, &model).unwrap();
    model.version = PROJECT_CONFIG_VERSION + 1;
    write_project_config(root, &model).unwrap();
    assert!(
        load_project_config(root)
            .unwrap()
            .unwrap()
            .from_newer_schema()
    );
    model.version = 0;
    assert!(matches!(
        write_project_config(root, &model),
        Err(SyncError::InvalidModel(_))
    ));
    assert_eq!(
        load_project_config(root).unwrap().unwrap().version,
        PROJECT_CONFIG_VERSION + 1
    );
    model.version = PROJECT_CONFIG_VERSION;
    model.working_set.clear();
    let published = write_synced(root, model.clone()).unwrap();
    assert_eq!(published.working_set, ["app"]);
    assert_eq!(discard_project_config(root).unwrap(), ["app"]);
    assert!(discard_project_config(root).unwrap().is_empty());
    assert!(load_project_config(root).unwrap().is_none());

    let blocked = tempfile::tempdir().unwrap();
    std::fs::write(blocked.path().join(".vlie"), "file").unwrap();
    assert!(matches!(
        write_project_config(blocked.path(), &model),
        Err(SyncError::IoError(_))
    ));
}

#[cfg(unix)]
#[test]
fn publication_maps_unserializable_paths_and_keeps_the_previous_model() {
    use std::os::unix::ffi::OsStrExt;
    use vlie_project_model::{DownloadFailure, DownloadFailureKind, FailedBuild};
    use vlie_sync_core::SyncError;
    use vlie_sync_core::model_file::{load_project_config, write_project_config};

    let dir = tempfile::tempdir().unwrap();
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [],
    }))
    .unwrap();
    write_project_config(dir.path(), &model).unwrap();
    let published = std::fs::read(dir.path().join(".vlie/project.json")).unwrap();
    model.failed_builds.push(FailedBuild {
        path: ".".into(),
        error: "download failed".into(),
        unresolved_only: false,
        downloads: vec![DownloadFailure {
            kind: DownloadFailureKind::Proxy,
            host: None,
            settings: Some(PathBuf::from(std::ffi::OsStr::from_bytes(
                b"settings-\xff.xml",
            ))),
            detail: "proxy refused".into(),
            offline: false,
        }],
    });
    assert!(matches!(
        write_project_config(dir.path(), &model),
        Err(SyncError::WriteError(_))
    ));
    assert_eq!(
        std::fs::read(dir.path().join(".vlie/project.json")).unwrap(),
        published
    );
    assert!(
        load_project_config(dir.path())
            .unwrap()
            .unwrap()
            .failed_builds
            .is_empty()
    );
}
