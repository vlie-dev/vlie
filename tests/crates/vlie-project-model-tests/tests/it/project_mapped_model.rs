// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::path_map::PathMap;
use vlie_project_model::{
    model::{PROJECT_CONFIG_VERSION, ProjectConfig},
    model_file::{translate_compiler_paths_from, translate_model, translate_model_from},
    path_map::SessionPaths,
};
use vlie_test_mocks::MemoryWorkspaceSource;

#[test]
fn maps_container_model_source_roots_and_classpath() {
    let base = std::path::absolute("virtual-mapped-model").unwrap();
    let root = base.join("workspace");
    let library = base.join("cache");
    let mut identity = MemoryWorkspaceSource::new(&base);
    identity.directory(&root);
    identity.directory(&library);
    let client_root = if cfg!(windows) {
        r"C:\workspace"
    } else {
        "/workspace"
    };
    let client_cache = if cfg!(windows) { r"C:\cache" } else { "/cache" };
    let map = PathMap::new_from(
        &identity,
        &[
            format!("{client_root}:{}", root.display()),
            format!("{client_cache}:{}", library.display()),
        ],
    )
    .unwrap();
    let session = SessionPaths::attach_from(
        &identity,
        map,
        PathBuf::from(client_root),
        Path::new("."),
        std::slice::from_ref(&root),
        std::slice::from_ref(&library),
    )
    .unwrap();
    let jar = library.join("example.jar");
    identity.file(&jar, b"archive");
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [{"id": "app", "source_roots": [{"path": format!("{client_root}/src"), "kind": "main", "language": "java"}], "dependencies": [{"id": "example:example:1", "group": "example", "artifact": "example", "version": "1", "scope": "compile", "path": format!("{client_cache}/example.jar")}]}]
    })).unwrap();
    model.build_files = Some(std::collections::BTreeMap::from([(
        format!("{client_root}/src/build.gradle"),
        "hash".to_owned(),
    )]));
    translate_model_from(&identity, &mut model, &root, &session).unwrap();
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
    identity.file(&friend, b"archive");
    let mut kotlin_args = vec![
        format!("-Xplugin={client_cache}/example.jar,{client_cache}/friend.jar"),
        format!("-Xfriend-paths={client_cache}/friend.jar,{client_cache}/example.jar"),
    ];
    translate_compiler_paths_from(&identity, &mut kotlin_args, &root, &session).unwrap();
    assert_eq!(
        kotlin_args,
        [
            format!("-Xplugin={},{}", jar.display(), friend.display()),
            format!("-Xfriend-paths={},{}", friend.display(), jar.display()),
        ]
    );
    model.modules[0].dependencies[0].path = format!("{client_root}2/example.jar");
    assert!(translate_model_from(&identity, &mut model, &root, &session).is_err());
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

#[test]
fn compiler_path_translation_resolves_java_and_kotlin_path_options() {
    let root = std::path::absolute("virtual-compiler-options").unwrap();
    let identity = MemoryWorkspaceSource::new(&root);
    let session = SessionPaths::attach_from(
        &identity,
        PathMap::new_from(&identity, &[]).unwrap(),
        root.clone(),
        Path::new("."),
        &[],
        &[],
    )
    .unwrap();
    let libs = root.join("lib");
    let source = root.join("src");
    let paths = std::env::join_paths([&libs, &source])
        .unwrap()
        .into_string()
        .unwrap();
    let local = std::env::join_paths(["lib", "src"])
        .unwrap()
        .into_string()
        .unwrap();
    let mut args = vec![
        "--module-path".to_owned(),
        local.clone(),
        format!("--patch-module=example.module={local}"),
        "--module-source-path".to_owned(),
        format!("example.module={local}"),
        "--system=none".to_owned(),
        format!("-Xbootclasspath:{local}"),
        "-Xfriend-paths=lib,src".to_owned(),
        "-Akey=lib".to_owned(),
    ];
    translate_compiler_paths_from(&identity, &mut args, &root, &session).unwrap();
    assert_eq!(
        args,
        [
            "--module-path".to_owned(),
            paths.clone(),
            format!("--patch-module=example.module={paths}"),
            "--module-source-path".to_owned(),
            format!("example.module={paths}"),
            "--system=none".to_owned(),
            format!("-Xbootclasspath:{paths}"),
            format!("-Xfriend-paths={},{}", libs.display(), source.display()),
            "-Akey=lib".to_owned(),
        ]
    );
    let mut outside = vec!["--processor-path".to_owned(), "../elsewhere.jar".to_owned()];
    assert!(translate_compiler_paths_from(&identity, &mut outside, &root, &session).is_err());
}
