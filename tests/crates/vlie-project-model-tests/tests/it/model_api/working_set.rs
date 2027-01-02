// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_project_model::ProjectConfig;
use vlie_project_model::model_file::{
    ModelWriteError, PROJECT_CONFIG_PATH, discard_project_config_raw as discard_project_config,
    load_project_config, write_project_config_raw as write_project_config,
    write_synced_raw as write_synced,
};

/// The names of the entries of `dir`, in order.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_resync_keeps_the_working_set_on_disk() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut config: ProjectConfig =
        serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
    config.working_set = vec![":core".into()];
    write_project_config(dir.path(), &config).unwrap();

    config.working_set.clear();
    write_project_config(dir.path(), &config).unwrap();
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(loaded.working_set, [":core"]);
}

/// REQ-9907: a working set outlives a model that breaks a rule, which a
/// sync replaces: neither its write nor a resync's removal loses it.
#[test]
fn a_working_set_outlives_a_model_that_breaks_a_rule() {
    let broken = r#"{"version": 4, "working_set": [":core"], "modules": [
        {"id": ":core", "source_roots": []}, {"id": ":core", "source_roots": []}]}"#;
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join(PROJECT_CONFIG_PATH);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, broken).unwrap();
    assert!(load_project_config(dir.path()).is_err());

    let synced: ProjectConfig = serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
    let written = write_synced(dir.path(), synced).unwrap();
    assert_eq!(written.working_set, [":core"]);

    std::fs::write(&path, broken).unwrap();
    assert_eq!(discard_project_config(dir.path()).unwrap(), [":core"]);
    assert!(!path.exists());
}

/// A model that can't be written says which file and why.
#[test]
fn a_failed_write_names_the_model() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join(".vlie"), "").unwrap();
    let model: ProjectConfig = serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
    let error = write_project_config(dir.path(), &model).unwrap_err();
    assert!(matches!(error, ModelWriteError::Io(_)), "{error:?}");
    let expected = dir.path().join(PROJECT_CONFIG_PATH);
    assert!(
        error.to_string().contains(&expected.display().to_string()),
        "{error}"
    );
}

/// A model that fails to replace the one on disk leaves no staging file.
#[test]
fn a_model_that_cannot_be_renamed_leaves_no_staging_file() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(PROJECT_CONFIG_PATH).join("blocks")).unwrap();
    let model: ProjectConfig = serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
    assert!(write_project_config(dir.path(), &model).is_err());
    assert_eq!(files_in(&dir.path().join(".vlie")), ["project.json"]);
}

/// REQ-1127: a module directory outside the workspace is refused, by the
/// write and by the loader; the oracle's absolute ones stay.
#[test]
fn a_module_directory_may_not_climb_out_of_the_workspace() {
    let dir = tempfile::TempDir::new().unwrap();
    let model = |path: &str| -> ProjectConfig {
        serde_json::from_value(serde_json::json!({
            "version": 4,
            "modules": [{"id": ":lib", "path": path, "source_roots": []}]
        }))
        .unwrap()
    };
    let result = write_project_config(dir.path(), &model("../lib"));
    let Err(ModelWriteError::Invalid(violation)) = result else {
        panic!("a module outside the workspace was written: {result:?}");
    };
    assert_eq!(violation.rule, "invalid module directory");
    assert_eq!(violation.module.as_deref(), Some(":lib"));
    for path in ["", ".", "lib", "/abs/lib"] {
        write_project_config(dir.path(), &model(path)).unwrap();
    }
    std::fs::write(
        dir.path().join(PROJECT_CONFIG_PATH),
        serde_json::to_string(&model("a/../../lib")).unwrap(),
    )
    .unwrap();
    let error = load_project_config(dir.path()).unwrap_err().to_string();
    assert!(error.contains("`a/../../lib`"), "{error}");
}

/// A relative archive path of a model is read from the workspace, not
/// from the directory the process runs in.
#[test]
fn a_relative_archive_path_starts_at_the_workspace() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(
        dir.path().join(PROJECT_CONFIG_PATH),
        r#"{"version": 4,
          "jar_pool": [{"id": "a", "group": "g", "artifact": "a", "version": "1",
            "path": "libs/a.jar", "source_path": "libs/a-sources.jar"},
            {"id": "b", "group": "g", "artifact": "b", "version": "1", "path": "/m2/b.jar"}],
          "modules": [{"id": ":app", "source_roots": [], "compilations": [
            {"name": "main", "source_roots": [], "scopes": [], "java_output": "out/main"}]}]}"#,
    )
    .unwrap();
    let model = load_project_config(dir.path()).unwrap().unwrap();
    let at_root = |path: &str| dir.path().join(path).to_string_lossy().into_owned();
    assert_eq!(model.jar_pool[0].path, at_root("libs/a.jar"));
    assert_eq!(
        model.jar_pool[0].source_path,
        Some(at_root("libs/a-sources.jar"))
    );
    assert_eq!(model.jar_pool[1].path, "/m2/b.jar");
    assert_eq!(
        model.modules[0].compilations[0].java_output,
        Some(at_root("out/main"))
    );
}

/// A model the loader rejects is never written: the write fails naming
/// the rule and the module, and leaves the model on disk as it was.
#[test]
fn writing_a_model_the_loader_rejects_fails_and_writes_nothing() {
    let dir = tempfile::TempDir::new().unwrap();
    let valid: ProjectConfig =
        serde_json::from_str(r#"{"version": 3, "modules": [{"id": ":core", "source_roots": []}]}"#)
            .unwrap();
    write_project_config(dir.path(), &valid).unwrap();
    let before = std::fs::read(dir.path().join(PROJECT_CONFIG_PATH)).unwrap();

    let invalid: ProjectConfig = serde_json::from_str(
        r#"{"version": 3, "modules": [{"id": ":core", "source_roots": []},
            {"id": ":nested", "source_roots": [{"path": "../outside/src", "kind": "main"}]}]}"#,
    )
    .unwrap();
    for result in [
        write_project_config(dir.path(), &invalid),
        write_synced(dir.path(), invalid.clone()).map(drop),
    ] {
        let Err(ModelWriteError::Invalid(violation)) = result else {
            panic!("an invalid model was written: {result:?}");
        };
        assert_eq!(violation.rule, "invalid source path or archive reference");
        assert_eq!(violation.module.as_deref(), Some(":nested"));
        assert!(violation.to_string().contains(":nested"));
    }
    assert_eq!(
        std::fs::read(dir.path().join(PROJECT_CONFIG_PATH)).unwrap(),
        before
    );
    assert_eq!(files_in(&dir.path().join(".vlie")), ["project.json"]);
}

/// A Kotlin variant record that names no `group:name` library is refused
/// with the module and compilation that hold it.
#[test]
fn writing_a_malformed_kotlin_variant_record_names_its_compilation() {
    let dir = tempfile::TempDir::new().unwrap();
    let model: ProjectConfig = serde_json::from_str(
        r#"{"version": 3, "modules": [{"id": ":kmp", "source_roots": [],
            "compilations": [{"name": "commonMain", "source_roots": [], "scopes": [],
                "kmp_variants": {"nogroup": ["commonMain"]}}]}]}"#,
    )
    .unwrap();
    let result = write_project_config(dir.path(), &model);
    let Err(ModelWriteError::Invalid(violation)) = result else {
        panic!("a malformed variant record was written: {result:?}");
    };
    assert_eq!(violation.rule, "invalid Kotlin variant record");
    assert_eq!(violation.module.as_deref(), Some(":kmp"));
    assert_eq!(violation.compilation.as_deref(), Some("commonMain"));
    assert!(!dir.path().join(PROJECT_CONFIG_PATH).exists());
}

/// The write refuses the schema version the loader refuses.
#[test]
fn writing_a_version_0_model_fails() {
    let dir = tempfile::TempDir::new().unwrap();
    let model: ProjectConfig = serde_json::from_str(r#"{"version": 0, "modules": []}"#).unwrap();
    let result = write_project_config(dir.path(), &model);
    let Err(ModelWriteError::Invalid(violation)) = result else {
        panic!("a version 0 model was written: {result:?}");
    };
    assert_eq!(violation.rule, "invalid project schema version");
    assert!(!dir.path().join(PROJECT_CONFIG_PATH).exists());
}

/// A model that fails the loader's check names the same rule and module
/// through the loader's error as through the write's.
#[test]
fn the_loader_names_the_module_a_model_breaks_a_rule_in() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(
        dir.path().join(PROJECT_CONFIG_PATH),
        r#"{"version": 3, "modules": [{"id": ":a", "source_roots": [{"path": "/abs/elsewhere", "kind": "main"}]}]}"#,
    )
    .unwrap();
    let error = load_project_config(dir.path()).unwrap_err();
    assert!(error.to_string().contains("module `:a`"), "{error}");
}

/// REQ-9907: the model a sync gets back from its write is the one on
/// disk: it carries the working set the earlier model named, and keeps
/// one of its own.
#[test]
fn a_synced_model_is_returned_as_written() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut earlier: ProjectConfig =
        serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
    earlier.working_set = vec![":core".into()];
    write_project_config(dir.path(), &earlier).unwrap();

    let mut synced = earlier.clone();
    synced.working_set.clear();
    let written = write_synced(dir.path(), synced).unwrap();
    assert_eq!(written.working_set, [":core"]);

    let mut synced = earlier;
    synced.working_set = vec![":web".into()];
    let written = write_synced(dir.path(), synced).unwrap();
    assert_eq!(written.working_set, [":web"]);
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(loaded.working_set, [":web"]);
}

/// REQ-8698, REQ-9907: a resync removes the model it discards and keeps
/// the working set it named.
#[test]
fn a_discarded_model_is_removed_and_gives_its_working_set() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut config: ProjectConfig = serde_json::from_str(
        r#"{"version": 2, "modules": [{"id": ":stale", "path": "stale", "source_roots": []}]}"#,
    )
    .unwrap();
    config.working_set = vec![":core".into()];
    write_project_config(dir.path(), &config).unwrap();

    assert_eq!(discard_project_config(dir.path()).unwrap(), [":core"]);
    assert!(load_project_config(dir.path()).unwrap().is_none());
}

/// REQ-8698: a model that doesn't load is removed all the same, with no
/// working set to keep, and no model is nothing to discard.
#[test]
fn a_model_that_doesnt_load_is_discarded_with_no_working_set() {
    let dir = tempfile::TempDir::new().unwrap();
    assert!(discard_project_config(dir.path()).unwrap().is_empty());

    let path = dir.path().join(PROJECT_CONFIG_PATH);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"version": 2, "mod"#).unwrap();
    assert!(discard_project_config(dir.path()).unwrap().is_empty());
    assert!(!path.exists());
}

#[test]
fn an_empty_working_set_holds_every_module() {
    let mut config: ProjectConfig =
        serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
    assert!(config.in_working_set(":anything"));
    config.working_set = vec![":core:*".into()];
    assert!(config.in_working_set(":core:api"));
    assert!(!config.in_working_set(":web"));
}

#[test]
fn model_publication_preserves_working_set_and_previous_bytes_on_failure() {
    use std::io::ErrorKind;
    use vlie_project_model::model_file::*;
    use vlie_test_mocks::{MemoryModelFileStore, MemoryWorkspaceSource};
    let root = std::path::absolute("virtual-model-file").unwrap();
    let path = root.join(PROJECT_CONFIG_PATH);
    let store = MemoryModelFileStore::new(MemoryWorkspaceSource::new(&root));
    assert!(load_project_config_from(&store, &root).unwrap().is_none());
    store.insert(&path, [0xff]);
    assert!(matches!(
        load_project_config_from(&store, &root),
        Err(ProjectConfigError::Unreadable { .. })
    ));
    store.insert(&path, "{");
    assert!(matches!(
        load_project_config_from(&store, &root),
        Err(ProjectConfigError::Malformed { .. })
    ));
    store.insert(&path,r#"{"version":4,"working_set":["core"],"modules":[{"id":"core","source_roots":[]},{"id":"core","source_roots":[]}]}"#);
    assert!(matches!(
        load_project_config_from(&store, &root),
        Err(ProjectConfigError::InvalidModel { .. })
    ));
    let model: ProjectConfig = serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    let published = write_synced_raw_from(&store, &root, model.clone()).unwrap();
    assert_eq!(published.working_set, ["core"]);
    assert_eq!(
        load_project_config_from(&store, &root)
            .unwrap()
            .unwrap()
            .working_set,
        ["core"]
    );
    let bytes = store.contents(&path).unwrap();
    store.write_error.set(Some(ErrorKind::StorageFull));
    let err = write_project_config_raw_from(&store, &root, &model).unwrap_err();
    assert!(matches!(err, ModelWriteError::Io(_)));
    assert!(err.to_string().contains(&path.display().to_string()));
    assert_eq!(store.contents(&path).unwrap(), bytes);
    store.write_error.set(None);
    store.remove_error.set(Some(ErrorKind::PermissionDenied));
    assert!(discard_project_config_raw_from(&store, &root).is_err());
    assert_eq!(store.contents(&path).unwrap(), bytes);
    store.remove_error.set(None);
    assert_eq!(
        discard_project_config_raw_from(&store, &root).unwrap(),
        ["core"]
    );
    assert!(
        discard_project_config_raw_from(&store, &root)
            .unwrap()
            .is_empty()
    );
    assert!(load_project_config_from(&store, &root).unwrap().is_none());
}

#[test]
fn published_model_loading_applies_session_translation_before_validation() {
    use std::io::ErrorKind;
    use vlie_project_model::model_file::*;
    use vlie_project_model::path_map::{PathMap, SessionPaths};
    use vlie_test_mocks::{MemoryModelFileStore, MemoryWorkspaceSource};

    let base = std::path::absolute("virtual-worker-model").unwrap();
    let root = base.join("root");
    let libs = base.join("cache");
    let client = base.join("client");
    let client_libs = base.join("client-cache");
    let mut paths = MemoryWorkspaceSource::new(&base);
    paths.directory(&root);
    paths.directory(&libs);
    let mut store = MemoryModelFileStore::new(paths);
    let map = PathMap::new_from(
        &store.paths,
        &[
            format!("{}:{}", client.display(), root.display()),
            format!("{}:{}", client_libs.display(), libs.display()),
        ],
    )
    .unwrap();
    store.session = Some(
        SessionPaths::attach_from(
            &store.paths,
            map,
            client.clone(),
            Path::new("."),
            std::slice::from_ref(&root),
            std::slice::from_ref(&libs),
        )
        .unwrap(),
    );
    let path = root.join(PROJECT_CONFIG_PATH);
    let model = |source: &Path| {
        serde_json::json!({
            "version":4,"modules":[{"id":"app","source_roots":[{"path":source,"kind":"source"}]}],
            "jar_pool":[{"id":"a","group":"g","artifact":"a","version":"1","path":client_libs.join("a.jar")}],
            "build_files":{(client.join("pom.xml").to_string_lossy()):"hash"}
        })
    };
    store.insert(
        &path,
        serde_json::to_vec(&model(&client.join("src"))).unwrap(),
    );
    let loaded = load_project_config_from(&store, &root).unwrap().unwrap();
    assert_eq!(loaded.modules[0].source_roots[0].path, "src");
    assert_eq!(
        loaded.jar_pool[0].path,
        libs.join("a.jar").to_string_lossy()
    );
    assert_eq!(
        loaded
            .build_files
            .unwrap()
            .get("pom.xml")
            .map(String::as_str),
        Some("hash")
    );
    store.insert(
        &path,
        serde_json::to_vec(&model(&client_libs.join("src"))).unwrap(),
    );
    assert!(matches!(
        load_project_config_from(&store, &root),
        Err(ProjectConfigError::Unreadable { .. })
    ));
    store.insert(
        &path,
        serde_json::to_vec(&model(&client.join("src"))).unwrap(),
    );
    store.session_error.set(Some(ErrorKind::InvalidData));
    assert!(matches!(
        load_project_config_from(&store, &root),
        Err(ProjectConfigError::Unreadable { .. })
    ));
}

#[test]
fn model_file_store_contract_holds_for_memory_and_disk() {
    use std::io::ErrorKind;
    use vlie_project_model::model_file::{
        DiskModelFileStore, ModelFileStore, discard_project_config_raw_from,
        load_project_config_from, write_project_config_raw_from,
    };
    use vlie_test_mocks::{MemoryModelFileStore, MemoryWorkspaceSource};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let memory = MemoryModelFileStore::new(MemoryWorkspaceSource::new(&root));
    for store in [&memory as &dyn ModelFileStore, &DiskModelFileStore] {
        let path = root.join(PROJECT_CONFIG_PATH);
        assert!(store.session().unwrap().is_none());
        assert_eq!(store.read(&path).unwrap_err().kind(), ErrorKind::NotFound);
        assert!(load_project_config_from(store, &root).unwrap().is_none());
        let model: ProjectConfig =
            serde_json::from_str(r#"{"version":4,"working_set":["core"],"modules":[]}"#).unwrap();
        write_project_config_raw_from(store, &root, &model).unwrap();
        let before = store.read(&path).unwrap();
        let aborted = store.write_atomic(&path, &mut |writer| {
            writer.write_all(b"partial bytes")?;
            Err(ModelWriteError::Io(ErrorKind::StorageFull.into()))
        });
        assert!(aborted.is_err());
        assert_eq!(store.read(&path).unwrap(), before);
        assert_eq!(
            load_project_config_from(store, &root)
                .unwrap()
                .unwrap()
                .working_set,
            ["core"]
        );
        assert_eq!(
            discard_project_config_raw_from(store, &root).unwrap(),
            ["core"]
        );
        assert_eq!(store.remove(&path).unwrap_err().kind(), ErrorKind::NotFound);
    }
}
