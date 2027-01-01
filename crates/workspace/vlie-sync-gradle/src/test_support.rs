// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle test support.

use std::path::PathBuf;

use super::*;
use vlie_sync_core::config::DependencyConfig;
use vlie_sync_core::config::ModuleConfig;

pub(super) fn empty_project_config() -> ProjectConfig {
    ProjectConfig {
        model_features: 0,
        build_files: None,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("gradle".to_string()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
    }
}

pub(super) fn module(id: &str, path: &str) -> ModuleConfig {
    ModuleConfig {
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
        id: id.to_string(),
        display_name: None,
        path: Some(path.to_string()),
        source_roots: Vec::new(),
        dependencies: Vec::new(),
        dependency_refs: Vec::new(),
        module_deps: Vec::new(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
    }
}

pub(super) fn jar(path: &str) -> DependencyConfig {
    DependencyConfig {
        id: path.to_string(),
        group: "g".to_string(),
        artifact: "a".to_string(),
        version: "1.0".to_string(),
        classifier: None,
        path: path.to_string(),
        source_path: None,
        scope: "compile".to_string(),
        direct: true,
    }
}

/// A build at a new temporary root whose wrapper names Gradle `release`
/// and stands in for it: it appends its `JAVA_HOME` and arguments to
/// `args.log`, fails as Gradle 6 fails on Java 25 when `JAVA_HOME` is a
/// Java 25 home, and otherwise writes an empty model.
pub(super) fn fake_gradle_build(release: &str) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
    std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
    std::fs::write(
        &properties,
        format!(
            "distributionUrl=https\\://services.gradle.org/distributions/gradle-{release}-bin.zip\n"
        ),
    )
    .unwrap();
    let model = serde_json::to_string(&empty_project_config()).unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             echo \"JAVA_HOME=$JAVA_HOME $*\" >> \"$(dirname \"$0\")/args.log\"\n\
             case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             if grep -q 'JAVA_VERSION=\"25' \"$JAVA_HOME/release\" 2>/dev/null; then\n\
               echo 'Could not initialize class org.codehaus.groovy.classgen.Verifier' >&2\n\
               echo 'BUILD FAILED' >&2\n\
               exit 1\n\
             fi\n\
             mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n"
        ),
    )
    .unwrap();
    tmp
}

/// A JDK home at `dir/<major>` whose `release` file names Java `major`.
pub(super) fn fake_jdk(dir: &Path, major: u32) -> PathBuf {
    let home = dir.join(major.to_string());
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{major}.0.1\"\n"),
    )
    .unwrap();
    home
}
