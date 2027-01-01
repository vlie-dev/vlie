// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::BootstrapReport;

pub(super) fn java_module(
    id: &str,
    release: Option<u8>,
    source: Option<u8>,
) -> vlie_project_model::ModuleConfig {
    vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: id.to_string(),
        display_name: None,
        path: Some(id.to_string()),
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: format!("{id}/src/main/java"),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }],
        dependencies: Vec::new(),
        module_deps: Vec::new(),
        compiler: Some(vlie_project_model::CompilerConfig {
            java_release: release,
            java_source: source,
            java_target: None,
            kotlin_version: None,
            kotlin_api_version: None,
            kotlin_language_version: None,
            kotlin_plugin_ids: Vec::new(),
            annotation_processors: Vec::new(),
            java_compiler_args: Vec::new(),
            java_compiler_command_line: false,
            kotlin_compiler_args: Vec::new(),
        }),
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    }
}

pub(super) fn project(
    modules: Vec<vlie_project_model::ModuleConfig>,
) -> vlie_project_model::ProjectConfig {
    vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        version: vlie_project_model::PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("maven".to_string()),
        working_set: Vec::new(),
        modules,
    }
}

/// A module of the project model with one Java source root per entry of
/// `roots`, as `(path, generated)`, depending on the modules `deps`.
pub(super) fn module_with_roots(
    name: &str,
    roots: &[(&str, bool)],
    deps: &[&str],
) -> vlie_project_model::ModuleConfig {
    vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: format!(":{name}"),
        display_name: None,
        path: None,
        source_roots: roots
            .iter()
            .map(|&(path, generated)| vlie_project_model::SourceRootConfig {
                path: path.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated,
                package_prefix: None,
                excludes: Vec::new(),
            })
            .collect(),
        dependencies: Vec::new(),
        module_deps: deps
            .iter()
            .map(|d| vlie_project_model::ModuleDepConfig {
                id: d.to_string(),
                scope: "compile".to_string(),
                exported: false,
                compilation: None,
            })
            .collect(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    }
}

pub(super) fn write_java(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Which of the indexed files the workspace treats as generated, by the
/// file name's stem.
pub(super) fn generated_stems(
    db: &VlieDatabase,
    vfs: &Vfs,
    report: &BootstrapReport,
) -> Vec<String> {
    let mut stems: Vec<String> = report
        .files_indexed
        .iter()
        .filter(|&&id| vlie_salsa::is_generated(db, db.lookup_file(id).unwrap()))
        .map(|&id| {
            vfs.file_path(id)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    stems.sort();
    stems
}
