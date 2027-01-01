// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::path_map::PathMap;
use vlie_project_model::{
    model::{PROJECT_CONFIG_VERSION, ProjectConfig},
    model_file::{translate_compiler_paths, translate_model},
    path_map::SessionPaths,
};

#[test]
fn maps_container_model_source_roots_and_classpath() {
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
    })).unwrap();
    model.build_files = Some(std::collections::BTreeMap::from([(
        format!("{client_root}/src/build.gradle"),
        "hash".to_owned(),
    )]));
    translate_model(&mut model, &root, &session).unwrap();
    assert_eq!(
        model
            .build_files
            .as_ref()
            .unwrap()
            .get("src/build.gradle")
            .map(String::as_str),
        Some("hash")
    );
    assert_eq!(model.modules[0].source_roots[0].path, "src");
    assert_eq!(model.modules[0].dependencies[0].path, jar.to_string_lossy());
    let friend = library.join("friend.jar");
    std::fs::write(&friend, b"archive").unwrap();
    let mut kotlin_args = vec![
        format!("-Xplugin={client_cache}/example.jar,{client_cache}/friend.jar"),
        format!("-Xfriend-paths={client_cache}/friend.jar,{client_cache}/example.jar"),
    ];
    translate_compiler_paths(&mut kotlin_args, &root, &session).unwrap();
    assert_eq!(
        kotlin_args,
        [
            format!("-Xplugin={},{}", jar.display(), friend.display()),
            format!("-Xfriend-paths={},{}", friend.display(), jar.display()),
        ]
    );
    model.modules[0].dependencies[0].path = format!("{client_root}2/example.jar");
    assert!(translate_model(&mut model, &root, &session).is_err());
}

/// An editor may open the workspace by another path than the canonical one
/// that translated model paths have.
#[test]
fn maps_a_container_model_opened_by_another_path() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let client_root = if cfg!(windows) {
        r"C:\workspace"
    } else {
        "/workspace"
    };
    let map = PathMap::new(&[format!("{client_root}:{}", root.display())]).unwrap();
    let session =
        SessionPaths::attach(map, PathBuf::from(client_root), Path::new("."), &[], &[]).unwrap();
    #[cfg(unix)]
    let links = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    let opened = {
        let link = links.path().join("workspace");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        link
    };
    #[cfg(windows)]
    let opened = PathBuf::from(
        vlie_project_model::trust::strip_verbatim_prefix(&root)
            .to_str()
            .unwrap()
            .replace('\\', "/"),
    );
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [{"id": "app", "path": "app", "source_roots": [
            {"path": format!("{client_root}/app/java"), "kind": "main", "language": "java"},
            {"path": "app/kotlin", "kind": "main", "language": "kotlin"},
        ]}]
    }))
    .unwrap();
    translate_model(&mut model, &opened, &session).unwrap();
    let module = &model.modules[0];
    assert_eq!(module.path.as_deref(), Some("app"));
    let roots: Vec<_> = module
        .source_roots
        .iter()
        .map(|source| source.path.replace('\\', "/"))
        .collect();
    assert_eq!(roots, ["app/java", "app/kotlin"]);
}
