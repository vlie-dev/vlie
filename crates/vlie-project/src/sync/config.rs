// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Config types and IO for the resolved project model.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::model_file::{
    PROJECT_CONFIG_PATH, ProjectConfigError, discard_project_config, load_project_config,
    write_project_config, write_synced,
};
#[cfg(test)]
use super::options::SyncError;

/// The names of the entries of `dir`, in order.
#[cfg(test)]
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn default_scope() -> String {
    "compile".into()
}

fn default_true() -> bool {
    true
}

/// Deserialized from .vlie/project.json. Raw config layer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub version: u32,
    /// Level of information recorded by the sync that produced this model.
    #[serde(default)]
    pub model_features: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_system: Option<String>,
    pub modules: Vec<ModuleConfig>,
    /// Every distinct dependency, referenced by index from
    /// [`ModuleConfig::dependency_refs`].
    ///
    /// In a large multi-project build the modules' classpaths overlap almost
    /// entirely — elasticsearch produced 44,189 dependency entries naming 709
    /// distinct jars, the same absolute paths written 62 times over. Pooling
    /// them keeps the model proportional to the *dependencies* rather than to
    /// modules times dependencies.
    ///
    /// Empty for a model written before this existed; those carry their jars
    /// inline in [`ModuleConfig::dependencies`] instead, and both are read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jar_pool: Vec<DependencyConfig>,
    /// The modules whose bodies are analyzed and whose diagnostics are
    /// reported, as module ids or `*` glob patterns (REQ-9907). Empty means
    /// every module. Modules outside it are still indexed, so names resolve
    /// into them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub working_set: Vec<String>,
    /// Whether the sync recorded every module edge, so each module sees
    /// only the modules its `module_deps` name (ADR-0387). `None`, in a model
    /// written before a sync stated it, falls back to the build system: the
    /// Gradle sync and the oracle always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_edges_complete: Option<bool>,
    /// The builds the Gradle build includes with `includeBuild`, as paths
    /// relative to its root, which sync merges as nested builds (REQ-9762).
    /// Keep these paths so freshness checks hash the same files after reload,
    /// even when the settings script computes a build path (REQ-0678).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub included_builds: Vec<String>,
    /// What keeps the model from being complete, so a measurement over it can
    /// name the builds (REQ-7067): a nested build that failed and keeps the
    /// outer model, the root build at path `.` when its model was salvaged
    /// from a run that failed or was interrupted (REQ-8698), and a Gradle
    /// build, successful or not, whose dependencies did not all resolve
    /// (REQ-8661).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_builds: Vec<FailedBuild>,
    /// xxHash3 digests of the build files read by the last sync, keyed by
    /// workspace-relative `/`-separated path (or canonical path for files
    /// outside the workspace). `None` for models without recorded hashes,
    /// which are stale until a sync writes them (REQ-0678).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_files: Option<BTreeMap<String, String>>,
}

/// A build whose part of the model is incomplete: where it is, relative to
/// the root, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedBuild {
    /// The build's directory, relative to the root, `.` for the root build.
    pub path: String,
    /// For a failed build, the first lines of the error its build tool gave.
    /// For unresolved Gradle dependencies, one `module <path>:` line per
    /// module naming each of them, after the tool's lines when the run also
    /// failed.
    pub error: String,
    /// The build itself succeeded and `error` only lists the dependencies it
    /// could not resolve.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unresolved_only: bool,
    /// The downloads the build tool couldn't make for this build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<super::download::DownloadFailure>,
}

impl ProjectConfig {
    /// Keep a build's source paths independent of its checkout location.
    pub(super) fn relativize_sources(&mut self, root: &Path) {
        let resolved_root = super::build_inputs::resolved(root);
        for module in &mut self.modules {
            let paths = module.source_roots.iter_mut().map(|r| &mut r.path).chain(
                module
                    .compilations
                    .iter_mut()
                    .flat_map(|c| &mut c.source_roots),
            );
            for path in paths {
                if path.is_empty() {
                    path.push('.');
                    continue;
                }
                let candidate = Path::new(path);
                let relative = candidate
                    .strip_prefix(root)
                    .ok()
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        if !candidate.is_absolute() {
                            return None;
                        }
                        let stripped = crate::trust::strip_verbatim_prefix(candidate);
                        if let Ok(relative) = stripped.strip_prefix(&resolved_root) {
                            return Some(relative.to_path_buf());
                        }
                        super::build_inputs::resolved(&stripped)
                            .strip_prefix(&resolved_root)
                            .ok()
                            .map(Path::to_path_buf)
                    });
                if let Some(relative) = relative {
                    *path = if relative.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        relative
                            .to_string_lossy()
                            .replace(std::path::MAIN_SEPARATOR, "/")
                    };
                }
            }
        }
    }

    /// Every field that holds a filesystem path of the build as a synced
    /// model spells it, absolute. Source roots are not among them: a model
    /// keeps those relative to its root already.
    pub(super) fn path_fields_mut(&mut self) -> Vec<&mut String> {
        let mut paths = Vec::new();
        let mut dependencies: Vec<&mut DependencyConfig> = self.jar_pool.iter_mut().collect();
        for module in &mut self.modules {
            dependencies.extend(&mut module.dependencies);
            for compilation in &mut module.compilations {
                paths.extend(&mut compilation.java_home);
                paths.extend(&mut compilation.java_output);
                paths.extend(compilation.other_outputs.iter_mut().map(|o| &mut o.path));
            }
        }
        for dependency in dependencies {
            paths.push(&mut dependency.path);
            paths.extend(&mut dependency.source_path);
        }
        paths
    }

    /// Whether module `id` is in the working set.
    pub fn in_working_set(&self, id: &str) -> bool {
        self.working_set.is_empty() || self.working_set.iter().any(|p| glob_matches(p, id))
    }

    /// Whether every build of the project synced in full: no nested build
    /// failed, the root build's model wasn't salvaged from a failed or
    /// interrupted run, no Gradle/Maven dependency was left unresolved, and
    /// no compilation lacks its classpath or generated sources, so the model
    /// may be reported as synced and stored as a complete template (REQ-8661,
    /// REQ-8698).
    pub fn is_complete(&self) -> bool {
        self.failed_builds.is_empty()
            && self.modules.iter().all(|m| {
                m.unresolved_dependencies.is_empty()
                    && !m.exported_classpath_incomplete
                    && m.compilations
                        .iter()
                        .all(|c| !c.classpath_incomplete && !c.generated_sources_incomplete)
            })
    }

    /// What keeps the model from being complete, for the user: each failed
    /// build, or build with unresolved dependencies or incomplete compilations,
    /// and its lines (REQ-8661, REQ-8698). `None` for a complete model.
    pub fn incomplete_report(&self) -> Option<String> {
        let mut report = String::new();
        for failed in &self.failed_builds {
            let what = if failed.unresolved_only {
                "left dependencies unresolved"
            } else {
                "failed"
            };
            report.extend(["\n  the build in ", &failed.path, " ", what, ":"]);
            let downloads = super::download::listed(&failed.downloads);
            for line in failed.error.lines().chain(downloads.lines()) {
                report.extend(["\n    ", line]);
            }
        }
        if report.is_empty() {
            for module in &self.modules {
                if !module.unresolved_dependencies.is_empty() {
                    report.extend(["\n  module ", &module.id, " has unresolved dependencies"]);
                }
                for compilation in &module.compilations {
                    if compilation.generated_sources_incomplete {
                        report.extend([
                            "\n  compilation ",
                            &module.id,
                            ":",
                            &compilation.name,
                            " is missing generated sources",
                        ]);
                    } else if compilation.classpath_incomplete {
                        report.extend([
                            "\n  compilation ",
                            &module.id,
                            ":",
                            &compilation.name,
                            " has an incomplete classpath",
                        ]);
                    }
                }
            }
        }
        (!report.is_empty()).then(|| report.split_off(1))
    }

    /// Whether the model was written in a schema newer than this reader's
    /// [`PROJECT_CONFIG_VERSION`], so the fields it doesn't know were
    /// ignored (REQ-1127).
    pub fn from_newer_schema(&self) -> bool {
        self.version > PROJECT_CONFIG_VERSION
    }
}

/// Whether `text` matches `pattern`, where `*` matches any run of characters,
/// including none, and every other character matches itself.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    wildcard_matches(&pattern, &text, |p| *p == '*', |p, c| p == c)
}

/// Whether the whole of `text` matches `pattern`, where an element `is_run`
/// accepts stands for any run of elements, including none, and any other
/// one takes a single element that `matches` it.
///
/// A mismatch only makes the last run take one more element, because a match
/// of what stands before that run never has to move. The match so takes at
/// most `pattern.len() * text.len()` steps and no recursion, whatever the
/// pattern a build file or a hand-edited model holds.
fn wildcard_matches<P, T>(
    pattern: &[P],
    text: &[T],
    is_run: impl Fn(&P) -> bool,
    matches: impl Fn(&P, &T) -> bool,
) -> bool {
    let (mut at_pattern, mut at_text) = (0, 0);
    // Where the pattern goes on after the last run, and the first element
    // that run doesn't take.
    let mut last_run: Option<(usize, usize)> = None;
    while let Some(element) = text.get(at_text) {
        match pattern.get(at_pattern) {
            Some(part) if is_run(part) => {
                at_pattern += 1;
                last_run = Some((at_pattern, at_text));
            }
            Some(part) if matches(part, element) => {
                at_pattern += 1;
                at_text += 1;
            }
            _ => {
                let Some((after_run, taken)) = last_run else {
                    return false;
                };
                last_run = Some((after_run, taken + 1));
                at_pattern = after_run;
                at_text = taken + 1;
            }
        }
    }
    pattern.iter().skip(at_pattern).all(is_run)
}

#[cfg(test)]
mod working_set_tests {
    use super::*;

    #[test]
    fn a_glob_matches_module_ids() {
        assert!(glob_matches(":core:*", ":core:api"));
        assert!(glob_matches("*api", ":core:api"));
        assert!(glob_matches(":core", ":core"));
        assert!(!glob_matches(":core", ":core:api"));
        assert!(!glob_matches(":web:*", ":core:api"));
        assert!(glob_matches("*", ""));
    }

    /// A pattern with many runs that almost matches ends at once: a build
    /// file or a hand-edited model can hold any pattern.
    #[test]
    fn a_pattern_with_many_runs_ends_at_once() {
        let started = std::time::Instant::now();
        let stars = "*a".repeat(40) + "b";
        let text = "a".repeat(200);
        assert!(!glob_matches(&stars, &text));
        assert!(!excluded_by(std::slice::from_ref(&stars), Path::new(&text)));
        let deep = "**/a/".repeat(40) + "b";
        let path: PathBuf = std::iter::repeat_n("a", 200).collect();
        assert!(!excluded_by(std::slice::from_ref(&deep), &path));
        assert!(excluded_by(&[deep], &path.join("b")));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    /// REQ-9903: a run gives back what it took too much of, within one
    /// segment and across directories.
    #[test]
    fn a_run_takes_as_much_as_the_rest_of_the_pattern_leaves() {
        let matches =
            |pattern: &str, path: &str| excluded_by(&[pattern.to_owned()], Path::new(path));
        assert!(matches("**/gen/**/A?.java", "gen/x/gen/y/z/AB.java"));
        assert!(matches("**/gen/A.java", "gen/gen/A.java"));
        assert!(matches("a/**", "a"));
        assert!(matches("*Test*.java", "MyTestTests.java"));
        assert!(!matches("**/gen/A.java", "gen/x/A.java"));
        assert!(!matches("A?.java", "A.java"));
        assert!(!matches("a/*/b", "a/b"));
        assert!(!matches("a/b", "a/b/c"));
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

        let synced: ProjectConfig =
            serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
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
        let model: ProjectConfig =
            serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
        let error = write_project_config(dir.path(), &model).unwrap_err();
        assert!(matches!(error, SyncError::IoError(_)), "{error:?}");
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
        let model: ProjectConfig =
            serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap();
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
        let Err(SyncError::InvalidModel(violation)) = result else {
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
        let valid: ProjectConfig = serde_json::from_str(
            r#"{"version": 3, "modules": [{"id": ":core", "source_roots": []}]}"#,
        )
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
            let Err(SyncError::InvalidModel(violation)) = result else {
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
        let Err(SyncError::InvalidModel(violation)) = result else {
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
        let model: ProjectConfig =
            serde_json::from_str(r#"{"version": 0, "modules": []}"#).unwrap();
        let result = write_project_config(dir.path(), &model);
        let Err(SyncError::InvalidModel(violation)) = result else {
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
}

impl ProjectConfig {
    /// Whether each module's [`ModuleConfig::module_deps`] names every module
    /// it is compiled against, so its type lookups can see only those
    /// modules (ADR-0387): what the sync states in
    /// [`Self::module_edges_complete`], or for a model that states nothing,
    /// whether it came from the Gradle sync or the oracle, which record every
    /// edge.
    pub fn module_deps_complete(&self) -> bool {
        self.module_edges_complete.unwrap_or(matches!(
            self.build_system.as_deref(),
            Some("gradle" | "bazel" | "oracle")
        ))
    }

    /// The build file that states `module`'s compiler options, under
    /// `workspace_root`: a Maven module's `pom.xml`, a Gradle project's
    /// `build.gradle.kts` or `build.gradle`, or `.vlie/project.json` where
    /// the module has no build file of its own (ADR-0545).
    pub fn descriptor_of(&self, workspace_root: &Path, module: &ModuleConfig) -> PathBuf {
        let path = Path::new(module.path.as_deref().unwrap_or(""));
        let dir = workspace_root.join(path.strip_prefix(".").unwrap_or(path));
        Self::module_descriptor(&dir, self.build_system.as_deref())
            .unwrap_or_else(|| workspace_root.join(".vlie/project.json"))
    }

    fn module_descriptor(root: &Path, build_system: Option<&str>) -> Option<PathBuf> {
        let candidates: &[&str] = match build_system {
            Some("gradle") => &["build.gradle.kts", "build.gradle"],
            Some("maven") => &["pom.xml"],
            Some("bazel") => &["BUILD.bazel", "BUILD"],
            _ => &[],
        };
        candidates
            .iter()
            .map(|name| root.join(name))
            .find(|path| vlie_common::filesystem::check_workspace(path).is_ok() && path.is_file())
    }

    /// The existing descriptor for a build root, honoring its known build system.
    /// A Gradle root may use its settings when it has no build script of its own.
    pub fn build_descriptor(root: &Path, build_system: Option<&str>) -> Option<PathBuf> {
        if build_system.is_none() {
            return Self::build_descriptor(root, Some("gradle"))
                .or_else(|| Self::build_descriptor(root, Some("maven")))
                .or_else(|| Self::build_descriptor(root, Some("bazel")));
        }
        Self::module_descriptor(root, build_system).or_else(|| match build_system {
            Some("gradle") => ["settings.gradle.kts", "settings.gradle"]
                .iter()
                .map(|name| root.join(name))
                .find(|path| {
                    vlie_common::filesystem::check_workspace(path).is_ok() && path.is_file()
                }),
            Some("bazel") => crate::detector::bazel_workspace_marker(root),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleConfig {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub source_roots: Vec<SourceRootConfig>,
    /// Dependencies carried inline. Written by older syncs and by backends
    /// with no pool; new Gradle models use [`Self::dependency_refs`].
    #[serde(default)]
    pub dependencies: Vec<DependencyConfig>,
    /// Indices into [`ProjectConfig::jar_pool`], with the scope this module
    /// uses each at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependency_refs: Vec<DependencyRef>,
    #[serde(default)]
    pub module_deps: Vec<ModuleDepConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compiler: Option<CompilerConfig>,
    /// The compilations the build runs for this module (ADR-0437). Empty
    /// when the sync names none; [`ModuleConfig::effective_compilations`]
    /// then derives `main` and `test` from the source roots and the
    /// dependency scopes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compilations: Vec<CompilationConfig>,
    /// Where javac's module system places the module's Java sources, when
    /// the build compiles them with a module source path or patches them
    /// into a module. `None` for javac's usual layout: one module whose
    /// `module-info.java`, if any, sits at a source root, or the unnamed
    /// module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_module: Option<JavaModulePlacement>,
    /// The JPMS module name declared for this module's artifact by a build
    /// plugin (such as `io.github.dmlloyd.module-info`,
    /// `moditect-maven-plugin`, or a manifest `Automatic-Module-Name`), when
    /// the module's compiled sources contain no `module-info.java` (REQ-6964).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_java_module: Option<String>,
    /// The group and artifact the build publishes this module under, which
    /// another build names it by in a dependency. `None` where the sync
    /// reads none, as from a model written before syncs recorded them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<ModuleCoordinates>,
    /// Consumer-visible compile classpath exported by this module in Gradle's
    /// `Usage.JAVA_API` (`apiElements` / `jvmApiElements`) order (`REQ-9759`,
    /// `REQ-9995`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exported_classpath: Vec<ClasspathItem>,
    /// Whether resolving this module's consumer-visible API variant failed or
    /// dropped unresolved artifacts, so nested consumers wired to it must keep
    /// their compilations marked incomplete (`REQ-8661`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exported_classpath_incomplete: bool,
    /// Dependency coordinates that could not be resolved for this module
    /// during sync (`REQ-8661`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved_dependencies: Vec<String>,
}

/// The Maven-style coordinates a module is published under: a Maven
/// module's `groupId` and `artifactId`, a Gradle project's `group` and its
/// artifact name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleCoordinates {
    /// The group, empty where the build declares none, as a Gradle project
    /// without a `group` has.
    #[serde(default)]
    pub group: String,
    /// The artifact name.
    pub artifact: String,
}

impl ModuleCoordinates {
    /// The group, or `None` where the build declares none.
    pub fn known_group(&self) -> Option<&str> {
        Some(self.group.as_str()).filter(|g| !g.is_empty())
    }
}

/// How a build compiles a module's Java sources into the module system, as
/// javac's `--module-source-path` and `--patch-module` options state it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JavaModulePlacement {
    /// Each source root is the directory of module `name` on a module
    /// source path, which every module so placed shares: javac compiles
    /// them together, in its multi-module mode.
    SourcePath { name: String },
    /// The sources are patched into module `name`, so each belongs to it.
    Patch { name: String },
}

/// A compilation in another module whose Kotlin internal declarations are visible.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilationReference {
    /// Producing module identifier.
    pub module: String,
    /// Compilation name within the producing module.
    pub compilation: String,
}

/// One compilation of a module: the source roots compiled together, the
/// dependency scopes its classpath takes, and the compilations of the same
/// module whose output it compiles against.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilationConfig {
    /// The compilation's name within its module, such as `main`, `test` or
    /// a Kotlin multiplatform target's `jvmMain`.
    pub name: String,
    /// The source root paths it compiles, as [`SourceRootConfig::path`]
    /// spells them.
    pub source_roots: Vec<String>,
    /// The dependency scopes on its classpath, as
    /// [`DependencyConfig::scope`] and [`DependencyRef::scope`] spell them.
    pub scopes: Vec<String>,
    /// The names of the same module's compilations it depends on, as `test`
    /// depends on `main`. These are source visibility edges, which may be
    /// mutual for mixed-language compilations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// The ABI and platform library set of this compilation.
    #[serde(default)]
    pub target_platform: vlie_common::TargetPlatform,
    /// Local compilation names whose internal declarations this compilation may use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub friend_compilations: Vec<String>,
    /// Module-qualified friends, such as Bazel associates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub friend_module_compilations: Vec<CompilationReference>,
    /// Direct source sets refined by this compilation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kmp_depends_on: Vec<String>,
    /// The variants the build resolved each Kotlin Multiplatform library to
    /// for this platform compilation, keyed by the library's
    /// `group:module`, as Gradle names them, such as
    /// `jvmApiElements-published`. A metadata compilation this one compiles
    /// reads, of the library's composite metadata archive, the source sets
    /// those variants include. Experimental interlibrary resolution omits
    /// fallback common metadata variants, as the plugin does. `None` when
    /// the sync records none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kmp_variants: Option<BTreeMap<String, Vec<String>>>,
    /// The consuming Kotlin Gradle plugin's metadata visibility rule for
    /// this shared source set. An absent field uses the all-platform rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kmp_metadata_visibility: Option<vlie_common::KmpMetadataVisibility>,
    /// Whether this source set is the default source set of a Kotlin
    /// target's compilation, the one the compilation is named after, as
    /// `jvmMain` is of the jvm target's `main` compilation. A shared source
    /// set reads, of a library's composite metadata, what the compilations
    /// whose default source sets refine it see; a source set a compilation
    /// only includes, such as `androidMain` beside `androidDebug`, is no
    /// compilation of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kmp_default_source_set: bool,
    /// Complete task arguments, including plugin options. Absent inherits the module's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kotlin_compiler_args: Option<Vec<String>>,
    /// The `--release` its compile task passes, where the sync reads one
    /// per compilation; with neither this nor [`Self::java_source`], the
    /// module's [`CompilerConfig`] decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_release: Option<u8>,
    /// The source level its compile task passes without a `--release`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_source: Option<u8>,
    /// The arguments its compile task passes to javac, where the sync reads
    /// them per compilation; `None` means the module's
    /// [`CompilerConfig::java_compiler_args`] apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_compiler_args: Option<Vec<String>>,
    /// Whether its Gradle `JavaCompile` task sets `options.fork` and a
    /// `forkOptions.executable`, so it runs javac's command line, which
    /// takes class name operands among its arguments. The Maven sync decides
    /// its operands from the compiler plugin's `<fork>` itself and leaves
    /// this unset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub java_compiler_command_line: bool,
    /// The home of the JDK whose javac the build compiles it with, where the
    /// build picks one by a toolchain, such as Gradle's `javaCompiler` or the
    /// Maven compiler plugin's `jdkToolchain` (REQ-9985). `None` means the
    /// JDK the build runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_home: Option<String>,
    /// The class output directory (`-d`) the build's javac writes for this
    /// compilation, as Maven and Gradle report it, after any step of the build
    /// that rewrites the classes. `None` when the build passes no output
    /// directory or in older models that did not record it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_output: Option<String>,
    /// The class directories compilers other than javac write for it, such
    /// as kotlinc's or ajc's, which its Java code and its dependents read as
    /// classes (REQ-9991).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_outputs: Vec<CompilerOutput>,
    /// Its classpath in the order the build passes it to javac: pooled
    /// archives and the compilations of this or another module (REQ-9995).
    /// Empty when the sync doesn't record the order; the scopes and the
    /// module edges then give the classpath, in the model's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classpath: Vec<ClasspathItem>,
    /// The files under its source roots its compiler compiles, where the
    /// build selects them for this compilation alone, as a Maven compiler
    /// execution's `<includes>` and `<excludes>` do. It replaces the
    /// [`SourceRootConfig::excludes`] of every root it compiles. `None`
    /// leaves each root's own excludes in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_filter: Option<SourceFilter>,
    /// Whether sync could not supply the full classpath for this compilation
    /// (unresolved dependencies, missing KMP metadata resolution, or a failed
    /// nested build fallback), so workspace bootstrap suppresses
    /// unresolved-symbol diagnostics on this compilation's views without
    /// suppressing complete sibling compilations.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub classpath_incomplete: bool,
    /// Whether one or more source generators feeding this compilation failed,
    /// could not be planned or created, or skipped a missing native codegen
    /// plugin. Because this compilation's own generated declarations are
    /// absent, workspace bootstrap marks this compilation and any compilation
    /// that transitively depends on it classpath-incomplete, while unrelated
    /// compilations remain complete.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated_sources_incomplete: bool,
}

/// The files under a source root that a compilation compiles, as Ant-style
/// patterns relative to the root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFilter {
    /// Patterns a file must match to be compiled; empty selects every file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    /// Patterns of files that are not compiled, whatever `includes` selects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
}

impl SourceFilter {
    /// A filter that skips the files `excludes` matches.
    pub fn excluding(excludes: &[String]) -> Self {
        Self {
            includes: Vec::new(),
            excludes: excludes.to_vec(),
        }
    }

    /// Whether it selects every file.
    pub fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    /// Whether the build compiles `relative`, a path under the root.
    pub fn admits(&self, relative: &Path) -> bool {
        (self.includes.is_empty() || excluded_by(&self.includes, relative))
            && !excluded_by(&self.excludes, relative)
    }
}

impl CompilationConfig {
    /// The files under `root` that this compilation compiles: its own
    /// [`source_filter`](Self::source_filter) where it has one, else what the
    /// root's [`excludes`](SourceRootConfig::excludes) leave.
    pub fn filter_for(&self, root: &SourceRootConfig) -> SourceFilter {
        self.source_filter
            .clone()
            .unwrap_or_else(|| SourceFilter::excluding(&root.excludes))
    }

    /// Whether it compiles a module's tests: Maven's and a derived model's
    /// `test`, a Gradle or Kotlin source set named `test` or `<target>Test`,
    /// or any compilation whose classpath takes the `test` scope.
    pub fn compiles_tests(&self) -> bool {
        self.name == "test"
            || self.name.ends_with("Test")
            || self.scopes.iter().any(|scope| scope == TEST_SCOPE)
    }
}

/// A class directory a compiler other than javac writes for a compilation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerOutput {
    /// The compiler, such as `kotlinc`, `ajc` or `groovyc`.
    pub compiler: String,
    /// The directory, absolute.
    pub path: String,
}

impl CompilerOutput {
    /// Whether Vlie analyzes the sources this compiler compiles, so a reader
    /// takes their declarations from source and not from this directory:
    /// javac's and kotlinc's, and kapt's Java stubs of Kotlin classes.
    pub fn analyzed_from_source(&self) -> bool {
        matches!(self.compiler.as_str(), "javac" | "kotlinc" | "kapt")
    }
}

/// One entry of a compilation's ordered classpath (REQ-9995).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ClasspathItem {
    /// An archive or class directory of [`ProjectConfig::jar_pool`], by
    /// index.
    Archive {
        /// The archive's index in the pool.
        #[serde(rename = "ref")]
        index: usize,
    },
    /// The output of a compilation of a module, this one or another: its
    /// classes, and the [`CompilationConfig::other_outputs`] of it.
    Compilation {
        /// The module's id.
        module: String,
        /// The compilation's name within the module.
        compilation: String,
    },
}

/// The dependency scope a sync writes for a test source set's dependencies.
const TEST_SCOPE: &str = "test";

/// The source root kind a sync writes for a test source set.
const TEST_ROOT_KIND: &str = "test";

impl ModuleConfig {
    /// The module's compilations: the ones the sync names, or else `main`,
    /// compiling every non-test source root against every dependency scope
    /// but `test`, and `test`, compiling the test roots against every scope
    /// and depending on `main`.
    ///
    /// A derived compilation with no source root is left out, so a module
    /// with no tests has `main` alone.
    pub fn effective_compilations(&self) -> Vec<CompilationConfig> {
        if !self.compilations.is_empty() {
            return self.compilations.clone();
        }
        let scopes = self.dependency_scopes();
        let roots = |test: bool| -> Vec<String> {
            self.source_roots
                .iter()
                .filter(|r| r.language.is_some() && (r.kind == TEST_ROOT_KIND) == test)
                .map(|r| r.path.clone())
                .collect()
        };
        let main = CompilationConfig {
            name: "main".into(),
            source_roots: roots(false),
            scopes: scopes
                .iter()
                .filter(|s| s.as_str() != TEST_SCOPE)
                .cloned()
                .collect(),
            ..CompilationConfig::default()
        };
        let read_main = if main.source_roots.is_empty() {
            Vec::new()
        } else {
            vec![main.name.clone()]
        };
        let test = CompilationConfig {
            name: "test".into(),
            source_roots: roots(true),
            scopes,
            depends_on: read_main.clone(),
            friend_compilations: read_main,
            ..CompilationConfig::default()
        };
        [main, test]
            .into_iter()
            .filter(|c| !c.source_roots.is_empty())
            .collect()
    }

    /// Every dependency scope the module's dependencies use, each once, in
    /// first-use order.
    fn dependency_scopes(&self) -> Vec<String> {
        let mut scopes: Vec<String> = Vec::new();
        let used = self
            .dependencies
            .iter()
            .map(|d| d.scope.as_str())
            .chain(self.dependency_refs.iter().map(|r| r.scope.as_str()))
            .chain(self.module_deps.iter().map(|d| d.scope.as_str()));
        for scope in used {
            if !scopes.iter().any(|s| s == scope) {
                scopes.push(scope.to_string());
            }
        }
        scopes
    }

    /// The home of the JDK whose platform classes `compilation` compiles
    /// against, where that isn't the JDK Vlie runs with: its toolchain's,
    /// when it compiles without `--release`, because `--release` reads the
    /// release's API from the compiling javac's `ct.sym` whatever that JDK
    /// is (REQ-9985).
    pub fn platform_home<'a>(&'a self, compilation: &'a CompilationConfig) -> Option<&'a str> {
        self.release_of(compilation)
            .is_none()
            .then_some(compilation.java_home.as_deref())
            .flatten()
    }

    /// The `--release` `compilation` compiles with: its own, or the
    /// module's where it states no level of its own. javac then reads the
    /// platform classes of that release from `ct.sym` (ADR-0645).
    pub fn release_of(&self, compilation: &CompilationConfig) -> Option<u8> {
        if compilation.java_release.is_some() || compilation.java_source.is_some() {
            return compilation.java_release;
        }
        self.compiler.as_ref().and_then(|c| c.java_release)
    }

    /// The `-source` level `compilation` compiles at: its own, or the
    /// module's where it states none.
    pub fn source_of(&self, compilation: &CompilationConfig) -> Option<u8> {
        compilation
            .java_source
            .or_else(|| self.compiler.as_ref().and_then(|c| c.java_source))
    }

    /// The class directories of compilers whose sources Vlie doesn't
    /// analyze, such as ajc's, that `compilation` reads (REQ-9993): its own,
    /// and those of each compilation on its classpath, which its ordered
    /// [`classpath`](CompilationConfig::classpath) names or else its
    /// `depends_on` and the module edges its scopes take.
    pub fn unanalyzed_outputs(
        &self,
        config: &ProjectConfig,
        compilation: &CompilationConfig,
    ) -> Vec<PathBuf> {
        // Fast path: almost no compilation declares non-analyzed other outputs;
        // avoid building a producer map across all modules on every call.
        let any_unanalyzed = config.modules.iter().any(|m| {
            m.compilations
                .iter()
                .any(|c| c.other_outputs.iter().any(|o| !o.analyzed_from_source()))
        });
        if !any_unanalyzed
            && compilation
                .other_outputs
                .iter()
                .all(|o| o.analyzed_from_source())
        {
            return Vec::new();
        }
        let producers: FxHashMap<(&str, &str), &CompilationConfig> = config
            .modules
            .iter()
            .flat_map(|module| {
                module
                    .compilations
                    .iter()
                    .filter(|c| c.other_outputs.iter().any(|o| !o.analyzed_from_source()))
                    .map(move |c| ((module.id.as_str(), c.name.as_str()), c))
            })
            .collect();
        let mut read: Vec<&CompilationConfig> = vec![compilation];
        if compilation.classpath.is_empty() {
            read.extend(
                compilation
                    .depends_on
                    .iter()
                    .filter_map(|name| producers.get(&(self.id.as_str(), name.as_str())).copied()),
            );
            read.extend(
                self.module_deps
                    .iter()
                    .filter(|d| compilation.scopes.contains(&d.scope))
                    .filter_map(|d| {
                        let name = d.compilation.as_deref().unwrap_or("main");
                        producers.get(&(d.id.as_str(), name)).copied()
                    }),
            );
        } else {
            read.extend(compilation.classpath.iter().filter_map(|item| {
                match item {
                    ClasspathItem::Compilation {
                        module,
                        compilation,
                    } => producers
                        .get(&(module.as_str(), compilation.as_str()))
                        .copied(),
                    ClasspathItem::Archive { .. } => None,
                }
            }));
        }
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: FxHashSet<PathBuf> = FxHashSet::default();
        for output in read.into_iter().flat_map(|c| &c.other_outputs) {
            if !output.analyzed_from_source() {
                let path = PathBuf::from(&output.path);
                if seen.insert(path.clone()) {
                    out.push(path);
                }
            }
        }
        out
    }

    /// The dependency records a compilation's classpath takes, each path once:
    /// the archives of its ordered [`classpath`](CompilationConfig::classpath)
    /// in that order where the sync recorded one, and otherwise each inline or
    /// pooled dependency whose scope the compilation lists.
    pub fn compilation_dependencies<'a>(
        &'a self,
        config: &'a ProjectConfig,
        compilation: &'a CompilationConfig,
    ) -> Vec<&'a DependencyConfig> {
        if !compilation.classpath.is_empty() {
            let mut seen: FxHashSet<&str> = FxHashSet::default();
            return compilation
                .classpath
                .iter()
                .filter_map(|item| match item {
                    ClasspathItem::Archive { index } => config.jar_pool.get(*index),
                    ClasspathItem::Compilation { .. } => None,
                })
                .filter(|dep| seen.insert(dep.path.as_str()))
                .collect();
        }
        self.dependencies_in_scopes(config, |scope| {
            compilation.scopes.iter().any(|s| s == scope)
        })
    }

    /// The paths of the dependency archives a compilation's classpath
    /// takes, each once: the archives of its ordered
    /// [`classpath`](CompilationConfig::classpath) in that order where the
    /// sync recorded one, and otherwise each inline or pooled dependency
    /// whose scope the compilation lists.
    pub fn compilation_archives(
        &self,
        config: &ProjectConfig,
        compilation: &CompilationConfig,
    ) -> Vec<PathBuf> {
        self.compilation_dependencies(config, compilation)
            .into_iter()
            .map(|dep| PathBuf::from(&dep.path))
            .collect()
    }

    /// The paths of every dependency archive the module names, whichever
    /// scope names it, each once: what javac's classpath for one of its
    /// compilations may leave out.
    pub fn module_archives(&self, config: &ProjectConfig) -> Vec<PathBuf> {
        self.dependencies_in_scopes(config, |_| true)
            .into_iter()
            .map(|dep| PathBuf::from(&dep.path))
            .collect()
    }

    fn dependencies_in_scopes<'a>(
        &'a self,
        config: &'a ProjectConfig,
        takes: impl Fn(&str) -> bool,
    ) -> Vec<&'a DependencyConfig> {
        let pooled = self
            .dependency_refs
            .iter()
            .filter(|r| takes(&r.scope))
            .filter_map(|r| config.jar_pool.get(r.index));
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        self.dependencies
            .iter()
            .filter(|d| takes(&d.scope))
            .chain(pooled)
            .filter(|dep| seen.insert(dep.path.as_str()))
            .collect()
    }
}

impl DependencyConfig {
    /// Resolved Maven identity. Local files have no coordinates.
    pub fn maven_coordinates(&self) -> Option<String> {
        [&self.group, &self.artifact, &self.version]
            .iter()
            .all(|s| !s.is_empty() && s.as_str() != "unknown")
            .then(|| format!("{}:{}:{}", self.group, self.artifact, self.version))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRootConfig {
    pub path: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default)]
    pub generated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_prefix: Option<String>,
    /// Ant-style patterns, relative to the root, of files under it that the
    /// build's compiler skips, such as `module-info.java` or `**/gwt/**`
    /// (REQ-9903).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
}

impl SourceRootConfig {
    /// Whether the build skips `relative`, a path under this root, because
    /// one of [`excludes`](Self::excludes) matches it.
    pub fn excludes_path(&self, relative: &Path) -> bool {
        excluded_by(&self.excludes, relative)
    }
}

/// Whether one of a source root's `excludes` patterns matches `relative`, a
/// path under that root (REQ-9903).
pub fn excluded_by(excludes: &[String], relative: &Path) -> bool {
    if excludes.is_empty() {
        return false;
    }
    let segments: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    excludes
        .iter()
        .any(|pattern| ant_pattern_matches(pattern, &segments))
}

/// Whether the Ant-style `pattern` matches the path `segments`: `**` stands
/// for any number of directories, `*` for any run of characters within one
/// segment and `?` for one character, and a pattern ending in `/` matches
/// everything under that directory, as Maven's and Gradle's source filters
/// read their patterns.
fn ant_pattern_matches(pattern: &str, segments: &[String]) -> bool {
    let mut pattern = pattern.trim().replace('\\', "/");
    if pattern.ends_with('/') {
        pattern.push_str("**");
    }
    let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    wildcard_matches(
        &parts,
        segments,
        |part| *part == "**",
        |part, segment| segment_matches(part, segment),
    )
}

/// Whether one pattern segment, with `*` and `?`, matches one path segment.
fn segment_matches(part: &str, segment: &str) -> bool {
    let part: Vec<char> = part.chars().collect();
    let segment: Vec<char> = segment.chars().collect();
    wildcard_matches(&part, &segment, |p| *p == '*', |p, c| *p == '?' || p == c)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DependencyConfig {
    pub id: String,
    pub group: String,
    pub artifact: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classifier: Option<String>,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default = "default_true")]
    pub direct: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleDepConfig {
    pub id: String,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub exported: bool,
    /// The compilation of the dependency whose output is on this module's
    /// classpath, such as `testFixtures`; `None` means its `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compilation: Option<String>,
}

/// One module's use of a pooled dependency.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DependencyRef {
    /// Index into [`ProjectConfig::jar_pool`].
    #[serde(rename = "ref")]
    pub index: usize,
    #[serde(default = "default_scope")]
    pub scope: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompilerConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_release: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_source: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_target: Option<u8>,
    /// The version of the Kotlin compiler that builds the module, with its
    /// patch number, such as `2.4.20`: the Kotlin Gradle or Maven plugin's,
    /// or the one a Gradle build sets in place of its plugin's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_api_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_language_version: Option<String>,
    /// Compiler plugins activated by the build without explicit jar paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kotlin_plugin_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotation_processors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub java_compiler_args: Vec<String>,
    /// Whether the module's Java compile runs javac's command line, as
    /// [`CompilationConfig::java_compiler_command_line`] says of one
    /// compilation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub java_compiler_command_line: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kotlin_compiler_args: Vec<String>,
}

/// The `project.json` schema a sync writes. Version 2 keeps a `--release`
/// level in `java_release` and a `-source` one in `java_source`; version 1
/// wrote either into `java_release`; version 3 added Kotlin Multiplatform
/// compilation metadata; version 4 records each compilation's class output
/// directory (`-d`) in [`CompilationConfig::java_output`].
///
/// A new version only adds fields and never changes what an existing field
/// means, so a reader of an older version loads a newer file by ignoring the
/// fields it doesn't know (REQ-1127).
pub const PROJECT_CONFIG_VERSION: u32 = 4;

/// The information recorded by the current sync. Bump when sync starts
/// recording a new field, and extend the feature inventory test.
pub const MODEL_FEATURES: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-1127: the baseline inventory for feature level 1. Exhaustive
    /// patterns require each added model field to be considered here.
    #[test]
    fn model_feature_inventory() {
        use super::super::DownloadFailure;

        macro_rules! fields {
            ($model:ident { $($field:ident),+ $(,)? }) => {
                let _: fn($model) = |$model { $($field),+ }| {
                    let _ = ($($field),+);
                };
            };
        }
        assert_eq!(MODEL_FEATURES, 1);
        fields!(ProjectConfig {
            version,
            model_features,
            synced_at,
            build_system,
            modules,
            jar_pool,
            working_set,
            module_edges_complete,
            included_builds,
            failed_builds,
            build_files,
        });
        fields!(FailedBuild {
            path,
            error,
            unresolved_only,
            downloads,
        });
        fields!(ModuleConfig {
            id,
            display_name,
            path,
            source_roots,
            dependencies,
            dependency_refs,
            module_deps,
            compiler,
            compilations,
            java_module,
            declared_java_module,
            coordinates,
            exported_classpath,
            exported_classpath_incomplete,
            unresolved_dependencies,
        });
        fields!(ModuleCoordinates { group, artifact });
        fields!(CompilationConfig {
            name,
            source_roots,
            scopes,
            depends_on,
            target_platform,
            friend_compilations,
            friend_module_compilations,
            kmp_depends_on,
            kmp_variants,
            kmp_metadata_visibility,
            kmp_default_source_set,
            kotlin_compiler_args,
            java_release,
            java_source,
            java_compiler_args,
            java_compiler_command_line,
            java_home,
            java_output,
            other_outputs,
            classpath,
            source_filter,
            classpath_incomplete,
            generated_sources_incomplete,
        });
        fields!(CompilationReference {
            module,
            compilation
        });
        fields!(SourceFilter { includes, excludes });
        fields!(CompilerOutput { compiler, path });
        fields!(SourceRootConfig {
            path,
            kind,
            language,
            generated,
            package_prefix,
            excludes,
        });
        fields!(DependencyConfig {
            id,
            group,
            artifact,
            version,
            classifier,
            path,
            source_path,
            scope,
            direct,
        });
        fields!(ModuleDepConfig {
            id,
            scope,
            exported,
            compilation,
        });
        fields!(DependencyRef { index, scope });
        fields!(CompilerConfig {
            java_release,
            java_source,
            java_target,
            kotlin_version,
            kotlin_api_version,
            kotlin_language_version,
            kotlin_plugin_ids,
            annotation_processors,
            java_compiler_args,
            java_compiler_command_line,
            kotlin_compiler_args,
        });
        fields!(DownloadFailure {
            kind,
            host,
            settings,
            detail,
            offline
        });
        let _: fn(JavaModulePlacement) = |placement| match placement {
            JavaModulePlacement::SourcePath { name } | JavaModulePlacement::Patch { name } => {
                let _ = name;
            }
        };
        let _: fn(ClasspathItem) = |item| match item {
            ClasspathItem::Archive { index } => {
                let _ = index;
            }
            ClasspathItem::Compilation {
                module,
                compilation,
            } => {
                let _ = (module, compilation);
            }
        };
    }

    #[test]
    fn descriptors_drop_leading_dot_components() {
        let root = tempfile::tempdir().unwrap();
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version":1,"build_system":"maven",
            "modules":[{"id":"root","path":".","source_roots":[]},
                       {"id":"child","path":"././child","source_roots":[]}]}"#,
        )
        .unwrap();
        std::fs::create_dir(root.path().join("child")).unwrap();
        for (module, path) in config.modules.iter().zip(["pom.xml", "child/pom.xml"]) {
            let expected = root.path().join(path);
            std::fs::write(&expected, "").unwrap();
            assert_eq!(
                config.descriptor_of(root.path(), module).as_os_str(),
                expected.as_os_str()
            );
        }
    }

    /// A version-1 model's level is a source level, unless the module's
    /// javac arguments pass `--release` with it.
    #[test]
    fn a_version_1_level_is_a_release_only_where_the_arguments_say_so() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 1, "modules": [
              {"id": ":a", "source_roots": [], "compiler": {"java_release": 17}},
              {"id": ":b", "source_roots": [], "compiler": {"java_release": 21,
                "java_compiler_args": ["-Xlint:all", "--release", "21"]}},
              {"id": ":c", "source_roots": [], "compiler": {"java_release": 11,
                "java_compiler_args": ["--release=11"]}}]}"#,
        )
        .unwrap();
        let config = load_project_config(dir.path()).unwrap().unwrap();
        let levels: Vec<(Option<u8>, Option<u8>)> = config
            .modules
            .iter()
            .map(|m| {
                let c = m.compiler.as_ref().unwrap();
                (c.java_release, c.java_source)
            })
            .collect();
        assert_eq!(
            levels,
            [(None, Some(17)), (Some(21), None), (Some(11), None)]
        );
        assert_eq!(config.version, PROJECT_CONFIG_VERSION);
    }

    /// REQ-9903: a source filter admits a file that one of its includes
    /// matches and none of its excludes does, and every file when empty.
    #[test]
    fn a_source_filter_admits_what_its_includes_select_less_its_excludes() {
        let filter = |includes: &[&str], excludes: &[&str]| SourceFilter {
            includes: includes.iter().map(|s| s.to_string()).collect(),
            excludes: excludes.iter().map(|s| s.to_string()).collect(),
        };
        let path = Path::new;
        assert!(filter(&[], &[]).admits(path("a/B.java")));
        let both = filter(&["**/*.java"], &["**/gwt/**"]);
        assert!(both.admits(path("a/B.java")));
        assert!(!both.admits(path("a/gwt/B.java")));
        assert!(!both.admits(path("a/B.kt")));
        let only_includes = filter(&["module-info.java"], &[]);
        assert!(only_includes.admits(path("module-info.java")));
        assert!(!only_includes.admits(path("a/B.java")));
        assert!(filter(&[], &["module-info.java"]).admits(path("a/B.java")));
    }

    /// REQ-9903: a root's excludes match as Maven's and Gradle's Ant-style
    /// source filters do.
    #[test]
    fn a_root_excludes_what_its_patterns_match() {
        let root = |excludes: &[&str]| SourceRootConfig {
            path: "src".into(),
            kind: "source".into(),
            language: Some("java".into()),
            generated: false,
            package_prefix: None,
            excludes: excludes.iter().map(|s| s.to_string()).collect(),
        };
        let path = Path::new;
        let top = root(&["module-info.java"]);
        assert!(top.excludes_path(path("module-info.java")));
        assert!(
            !top.excludes_path(path("a/module-info.java")),
            "a pattern without a directory names a file at the top of the root"
        );
        let deep = root(&["**/module-info.java"]);
        assert!(deep.excludes_path(path("module-info.java")));
        assert!(deep.excludes_path(path("a/b/module-info.java")));
        let dir = root(&["com/google/common/gwt/"]);
        assert!(dir.excludes_path(path("com/google/common/gwt/A.java")));
        assert!(!dir.excludes_path(path("com/google/common/A.java")));
        let glob = root(&["**/*Test?.java"]);
        assert!(glob.excludes_path(path("p/FooTest1.java")));
        assert!(!glob.excludes_path(path("p/FooTest.java")));
        assert!(!root(&[]).excludes_path(path("A.java")));
    }

    #[test]
    fn project_config_serialization_roundtrip() {
        let config = ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: Some("2026-06-07T12:00:00Z".to_string()),
            build_system: Some("gradle".to_string()),
            modules: vec![ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":app".to_string(),
                display_name: Some("app".to_string()),
                path: Some("app".to_string()),
                source_roots: vec![SourceRootConfig {
                    path: "app/src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: vec![],
                }],
                dependencies: vec![DependencyConfig {
                    id: "com.google.guava:guava:33.0.0".to_string(),
                    group: "com.google.guava".to_string(),
                    artifact: "guava".to_string(),
                    version: "33.0.0".to_string(),
                    classifier: None,
                    path: "/Users/test/.gradle/guava.jar".to_string(),
                    source_path: None,
                    scope: "compile".to_string(),
                    direct: true,
                }],
                module_deps: vec![ModuleDepConfig {
                    id: ":core".to_string(),
                    scope: "compile".to_string(),
                    exported: true,
                    compilation: None,
                }],
                compiler: Some(CompilerConfig {
                    java_release: Some(17),
                    java_source: None,
                    java_target: None,
                    kotlin_version: None,
                    kotlin_api_version: None,
                    kotlin_language_version: None,
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: vec![],
                    java_compiler_args: vec!["-Xlint:all".to_string()],
                    java_compiler_command_line: false,
                    kotlin_compiler_args: vec![],
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };

        let json = serde_json::to_string_pretty(&config).unwrap();
        let deserialized: ProjectConfig = serde_json::from_str(&json).unwrap();

        assert_eq!(deserialized.version, 1);
        assert_eq!(deserialized.modules.len(), 1);
        assert_eq!(deserialized.modules[0].id, ":app");
        assert_eq!(deserialized.modules[0].source_roots.len(), 1);
        assert_eq!(deserialized.modules[0].dependencies.len(), 1);
        assert_eq!(deserialized.modules[0].module_deps.len(), 1);
        let compiler = deserialized.modules[0].compiler.as_ref().unwrap();
        assert_eq!(compiler.java_release, Some(17));
        assert_eq!(compiler.java_compiler_args, vec!["-Xlint:all"]);
    }

    #[test]
    fn project_config_minimal() {
        let json = r#"{
            "version": 1,
            "modules": []
        }"#;
        let config: ProjectConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.version, 1);
        assert!(config.modules.is_empty());
        assert!(config.synced_at.is_none());
        assert!(config.build_system.is_none());
    }

    /// A module's coordinates read back as the Gradle init script writes
    /// them, an empty group as no known group, and a model that records
    /// none as `None`.
    #[test]
    fn module_coordinates_read_back_from_the_model() {
        let json = r#"{"version": 2, "modules": [
            {"id": ":core", "source_roots": [],
             "coordinates": {"group": "org.example", "artifact": "core-lib"}},
            {"id": ":app", "source_roots": [],
             "coordinates": {"group": "", "artifact": "app"}},
            {"id": ":old", "source_roots": []}
        ]}"#;
        let config: ProjectConfig = serde_json::from_str(json).unwrap();
        let coordinates: Vec<_> = config
            .modules
            .iter()
            .map(|m| {
                m.coordinates
                    .as_ref()
                    .map(|c| (c.known_group(), c.artifact.as_str()))
            })
            .collect();
        assert_eq!(
            coordinates,
            [
                Some((Some("org.example"), "core-lib")),
                Some((None, "app")),
                None
            ]
        );
    }

    #[test]
    fn write_and_load_project_config() {
        let dir = tempfile::TempDir::new().unwrap();
        let config = ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: Some("2026-06-07T12:00:00Z".to_string()),
            build_system: Some("gradle".to_string()),
            modules: vec![ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":app".to_string(),
                display_name: Some("app".to_string()),
                path: Some("app".to_string()),
                source_roots: vec![SourceRootConfig {
                    path: "app/src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: vec![],
                }],
                dependencies: vec![],
                module_deps: vec![],
                compiler: Some(CompilerConfig {
                    java_release: Some(17),
                    java_source: None,
                    java_target: None,
                    kotlin_version: None,
                    kotlin_api_version: None,
                    kotlin_language_version: None,
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: vec![],
                    java_compiler_args: vec![],
                    java_compiler_command_line: false,
                    kotlin_compiler_args: vec![],
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };

        write_project_config(dir.path(), &config).unwrap();

        // A version-1 `java_release` may have been a `-source` level, so it
        // loads as one.
        let loaded = load_project_config(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.version, PROJECT_CONFIG_VERSION);
        assert_eq!(loaded.modules.len(), 1);
        assert_eq!(loaded.modules[0].id, ":app");
        let compiler = loaded.modules[0].compiler.as_ref().unwrap();
        assert_eq!(compiler.java_release, None);
        assert_eq!(compiler.java_source, Some(17));

        // A current file keeps its release.
        let current = ProjectConfig {
            version: PROJECT_CONFIG_VERSION,
            ..config
        };
        write_project_config(dir.path(), &current).unwrap();
        let loaded = load_project_config(dir.path()).unwrap().unwrap();
        let compiler = loaded.modules[0].compiler.as_ref().unwrap();
        assert_eq!(compiler.java_release, Some(17));
        assert_eq!(compiler.java_source, None);
    }

    #[test]
    fn load_project_config_missing() {
        let dir = tempfile::TempDir::new().unwrap();
        let loaded = load_project_config(dir.path()).unwrap();
        assert!(loaded.is_none());
    }

    /// REQ-1127: a model a newer sync wrote loads with every field this
    /// reader knows, ignores the ones it doesn't, keeps its version and says
    /// it came from a newer schema.
    #[test]
    fn a_newer_schema_loads_forward_compatibly() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 0, "future_field": {"a": [1, 2]}, "modules": [
              {"id": ":app", "source_roots": [], "future_module_field": true,
               "compiler": {"java_release": 21, "future_compiler_field": "x"}}]}"#
                .replace(
                    "\"version\": 0",
                    &format!("\"version\": {}", PROJECT_CONFIG_VERSION + 1),
                ),
        )
        .unwrap();
        let config = load_project_config(dir.path()).unwrap().unwrap();
        assert_eq!(config.version, PROJECT_CONFIG_VERSION + 1);
        assert!(config.from_newer_schema());
        assert_eq!(config.modules[0].id, ":app");
        let compiler = config.modules[0].compiler.as_ref().unwrap();
        assert_eq!(
            compiler.java_release,
            Some(21),
            "a newer level stays a release"
        );
        assert!(config.is_complete());
    }

    /// REQ-1127: a model that doesn't parse, as one a killed write truncated,
    /// is an error the caller reports, not a missing model.
    #[test]
    fn a_malformed_model_is_an_error_not_a_missing_one() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 2, "modules": [{"id": ":app", "sou"#,
        )
        .unwrap();
        let loaded = load_project_config(dir.path());
        assert!(
            matches!(loaded, Err(ProjectConfigError::Malformed { .. })),
            "{loaded:?}"
        );
        let message = loaded.unwrap_err().to_string();
        assert!(message.contains("isn't a valid project model"), "{message}");
    }

    /// REQ-1127: an unreadable `.vlie/project.json` (such as a directory at
    /// that path) surfaces [`ProjectConfigError::Unreadable`] instead of
    /// reading as absent.
    #[test]
    fn an_unreadable_model_is_an_error_not_a_missing_one() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie/project.json")).unwrap();
        let loaded = load_project_config(dir.path());
        assert!(
            matches!(loaded, Err(ProjectConfigError::Unreadable { .. })),
            "{loaded:?}"
        );
        let message = loaded.unwrap_err().to_string();
        assert!(message.contains("can't read"), "{message}");
    }

    /// A write replaces the model whole and leaves no staging file behind.
    #[test]
    fn a_write_replaces_the_model_whole() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut config: ProjectConfig =
            serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
        write_project_config(dir.path(), &config).unwrap();
        config.synced_at = Some("now".into());
        write_project_config(dir.path(), &config).unwrap();
        let loaded = load_project_config(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.synced_at.as_deref(), Some("now"));
        assert_eq!(files_in(&dir.path().join(".vlie")), ["project.json"]);
    }

    fn root(path: &str, kind: &str) -> SourceRootConfig {
        SourceRootConfig {
            path: path.into(),
            kind: kind.into(),
            language: Some("java".into()),
            generated: false,
            package_prefix: None,
            excludes: vec![],
        }
    }

    fn dependency(path: &str, scope: &str) -> DependencyConfig {
        DependencyConfig {
            id: path.into(),
            group: "g".into(),
            artifact: path.into(),
            version: "1".into(),
            classifier: None,
            path: path.into(),
            source_path: None,
            scope: scope.into(),
            direct: true,
        }
    }

    /// ADR-0437: a module the sync gives no compilations compiles `main`
    /// without the test-scoped dependencies and `test` with every one, on
    /// top of `main`.
    #[test]
    fn a_module_without_compilations_derives_main_and_test() {
        let config = ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: PROJECT_CONFIG_VERSION,
            synced_at: None,
            build_system: Some("gradle".into()),
            jar_pool: vec![dependency("/pool/junit.jar", "compile")],
            working_set: Vec::new(),
            modules: vec![ModuleConfig {
                id: ":app".into(),
                display_name: None,
                path: None,
                source_roots: vec![
                    root("src/main/java", "source"),
                    root("src/test/java", "test"),
                    SourceRootConfig {
                        language: None,
                        ..root("src/test/resources", "test-resource")
                    },
                ],
                dependencies: vec![dependency("/libs/guava.jar", "compile")],
                dependency_refs: vec![DependencyRef {
                    index: 0,
                    scope: "test".into(),
                }],
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        let module = &config.modules[0];
        let compilations = module.effective_compilations();
        let names: Vec<&str> = compilations.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["main", "test"]);
        assert_eq!(compilations[0].source_roots, ["src/main/java"]);
        assert_eq!(compilations[1].source_roots, ["src/test/java"]);
        assert_eq!(compilations[1].depends_on, ["main"]);

        let main = module.compilation_archives(&config, &compilations[0]);
        assert_eq!(main, [PathBuf::from("/libs/guava.jar")]);
        let test = module.compilation_archives(&config, &compilations[1]);
        assert_eq!(
            test,
            [
                PathBuf::from("/libs/guava.jar"),
                PathBuf::from("/pool/junit.jar")
            ]
        );
    }

    /// A compilation compiles tests by its name or by taking the `test`
    /// scope, and `main` or a platform target's main never does.
    #[test]
    fn a_compilation_compiles_tests_by_its_name_or_its_test_scope() {
        let compilation = |name: &str, scopes: &[&str]| CompilationConfig {
            name: name.into(),
            source_roots: Vec::new(),
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            depends_on: Vec::new(),
            target_platform: Default::default(),
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        };
        assert!(compilation("test", &[]).compiles_tests());
        assert!(compilation("jvmTest", &["jvmTest"]).compiles_tests());
        assert!(compilation("integration", &["compile", "test"]).compiles_tests());
        assert!(!compilation("main", &["compile", "provided"]).compiles_tests());
        assert!(!compilation("jvmMain", &["jvmMain"]).compiles_tests());
        assert!(!compilation("compile-java11", &["compile"]).compiles_tests());
    }

    /// A sync that names its compilations keeps them as written.
    #[test]
    fn a_module_with_compilations_keeps_them() {
        let named = CompilationConfig {
            name: "jvmMain".into(),
            source_roots: vec!["src/commonMain/kotlin".into(), "src/jvmMain/kotlin".into()],
            scopes: vec!["jvmMain".into()],
            depends_on: Vec::new(),
            target_platform: Default::default(),
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        };
        let module = ModuleConfig {
            id: ":kmp".into(),
            display_name: None,
            path: None,
            source_roots: vec![root("src/jvmMain/kotlin", "source")],
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: vec![named.clone()],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        assert_eq!(module.effective_compilations(), [named]);
    }

    /// REQ-9993: a compilation reads the class directories of compilers
    /// whose sources Vlie doesn't analyze, its own and those of each
    /// compilation it reads, through its ordered classpath or its edges;
    /// kotlinc's it reads from source. REQ-9995: an ordered compilation's
    /// archives are its classpath's, in that order.
    #[test]
    fn a_compilation_reads_the_classes_of_compilers_vlie_does_not_analyze() {
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 2,
              "jar_pool": [
                {"id": "b", "group": "g", "artifact": "b", "version": "1", "path": "/r/b.jar"},
                {"id": "a", "group": "g", "artifact": "a", "version": "1", "path": "/r/a.jar"}],
              "modules": [
                {"id": ":aspects", "source_roots": [], "compilations": [
                  {"name": "main", "source_roots": [], "scopes": ["compile"],
                   "other_outputs": [{"compiler": "ajc", "path": "/o/aspectj/main"},
                                     {"compiler": "kotlinc", "path": "/o/kotlin/main"}]},
                  {"name": "test", "source_roots": [], "scopes": ["test"],
                   "depends_on": ["main"]}]},
                {"id": ":app", "source_roots": [], "compilations": [
                  {"name": "main", "source_roots": [], "scopes": ["compile"],
                   "classpath": [{"ref": 0}, {"module": ":aspects", "compilation": "main"}, {"ref": 1}]}]}]}"#,
        )
        .unwrap();
        let compilation = |module: usize, name: &str| {
            config.modules[module]
                .effective_compilations()
                .into_iter()
                .find(|c| c.name == name)
                .unwrap()
        };
        let aspects = &config.modules[0];
        assert_eq!(
            aspects.unanalyzed_outputs(&config, &compilation(0, "main")),
            [PathBuf::from("/o/aspectj/main")]
        );
        assert_eq!(
            aspects.unanalyzed_outputs(&config, &compilation(0, "test")),
            [PathBuf::from("/o/aspectj/main")]
        );
        let app = &config.modules[1];
        assert_eq!(
            app.unanalyzed_outputs(&config, &compilation(1, "main")),
            [PathBuf::from("/o/aspectj/main")]
        );
        assert_eq!(
            app.compilation_archives(&config, &compilation(1, "main")),
            [PathBuf::from("/r/b.jar"), PathBuf::from("/r/a.jar")]
        );
    }

    /// REQ-9993: a module without named compilations reads the classes of the
    /// modules its edges name, for the scopes a compilation takes.
    #[test]
    fn a_derived_compilation_reads_unanalyzed_classes_through_its_module_edges() {
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 4, "modules": [
                {"id": ":groovy", "source_roots": [], "compilations": [
                  {"name": "main", "source_roots": [], "scopes": [],
                   "other_outputs": [{"compiler": "groovyc", "path": "/o/groovy/main"}]},
                  {"name": "testFixtures", "source_roots": [], "scopes": [],
                   "other_outputs": [{"compiler": "groovyc", "path": "/o/groovy/fixtures"}]}]},
                {"id": ":app",
                 "source_roots": [{"path": "app/src", "kind": "source", "language": "java"},
                                  {"path": "app/test", "kind": "test", "language": "java"}],
                 "module_deps": [{"id": ":groovy"},
                   {"id": ":groovy", "scope": "test", "compilation": "testFixtures"}]}]}"#,
        )
        .unwrap();
        let app = &config.modules[1];
        let read: Vec<_> = app
            .effective_compilations()
            .iter()
            .map(|c| (c.name.clone(), app.unanalyzed_outputs(&config, c)))
            .collect();
        let main = PathBuf::from("/o/groovy/main");
        let fixtures = PathBuf::from("/o/groovy/fixtures");
        assert_eq!(
            read,
            [
                ("main".to_owned(), vec![main.clone()]),
                ("test".to_owned(), vec![main, fixtures]),
            ]
        );
    }

    #[test]
    fn default_scope_and_true() {
        assert_eq!(default_scope(), "compile");
        assert!(default_true());
    }

    #[cfg(unix)]
    #[test]
    fn relativize_sources_resolves_missing_roots_under_aliased_workspace() {
        use std::os::unix::fs::symlink;

        let real = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(real.path().join("src/main/java")).unwrap();
        std::fs::create_dir_all(real.path().join("src/main/kotlin")).unwrap();
        let alias_parent = tempfile::tempdir().unwrap();
        let alias = alias_parent.path().join("alias");
        symlink(real.path(), &alias).unwrap();

        let mut config: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": PROJECT_CONFIG_VERSION,
            "modules": [{
                "id": ":root",
                "path": ".",
                "source_roots": [
                    {"path": alias.join("src/main/java").to_string_lossy(), "kind": "source", "language": "java"},
                    {"path": alias.join("src/main/kotlin").to_string_lossy(), "kind": "source", "language": "kotlin"},
                    {"path": alias.join("src/test/java").to_string_lossy(), "kind": "test", "language": "java"},
                    {"path": alias.join("src/test/kotlin").to_string_lossy(), "kind": "test", "language": "kotlin"}
                ],
                "compilations": [{
                    "name": "test",
                    "source_roots": [
                        alias.join("src/test/java").to_string_lossy(),
                        alias.join("src/test/kotlin").to_string_lossy()
                    ],
                    "scopes": ["compile", "test"]
                }]
            }]
        }))
        .unwrap();

        config.relativize_sources(real.path());
        assert_eq!(config.modules[0].source_roots[0].path, "src/main/java");
        assert_eq!(config.modules[0].source_roots[1].path, "src/main/kotlin");
        assert_eq!(config.modules[0].source_roots[2].path, "src/test/java");
        assert_eq!(config.modules[0].source_roots[3].path, "src/test/kotlin");
        assert_eq!(
            config.modules[0].compilations[0].source_roots,
            ["src/test/java", "src/test/kotlin"]
        );
    }

    #[test]
    fn relativize_sources_resolves_existing_and_missing_java_and_kotlin_roots_across_verbatim_and_ordinary_paths()
     {
        let tmp = tempfile::tempdir().unwrap();
        let canonical = tmp.path().canonicalize().unwrap();
        let ordinary = crate::trust::strip_verbatim_prefix(&canonical);
        std::fs::create_dir_all(ordinary.join("src/main/java")).unwrap();
        std::fs::create_dir_all(ordinary.join("src/main/kotlin")).unwrap();

        for (root, candidate_base) in [(&canonical, &ordinary), (&ordinary, &canonical)] {
            let mut config: ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": PROJECT_CONFIG_VERSION,
                "modules": [{
                    "id": ":root",
                    "path": ".",
                    "source_roots": [
                        {"path": candidate_base.join("src/main/java").to_string_lossy(), "kind": "source", "language": "java"},
                        {"path": candidate_base.join("src/main/kotlin").to_string_lossy(), "kind": "source", "language": "kotlin"},
                        {"path": candidate_base.join("src/test/java").to_string_lossy(), "kind": "test", "language": "java"},
                        {"path": candidate_base.join("src/test/kotlin").to_string_lossy(), "kind": "test", "language": "kotlin"}
                    ],
                    "compilations": [{
                        "name": "test",
                        "source_roots": [
                            candidate_base.join("src/test/java").to_string_lossy(),
                            candidate_base.join("src/test/kotlin").to_string_lossy()
                        ],
                        "scopes": ["compile", "test"]
                    }]
                }]
            }))
            .unwrap();
            config.relativize_sources(root);
            assert_eq!(
                config.modules[0]
                    .source_roots
                    .iter()
                    .map(|r| r.path.as_str())
                    .collect::<Vec<_>>(),
                [
                    "src/main/java",
                    "src/main/kotlin",
                    "src/test/java",
                    "src/test/kotlin"
                ],
                "root: {root:?}, candidate_base: {candidate_base:?}"
            );
            assert_eq!(
                config.modules[0].compilations[0].source_roots,
                ["src/test/java", "src/test/kotlin"],
                "root: {root:?}, candidate_base: {candidate_base:?}"
            );
        }
    }

    #[test]
    fn older_models_read_missing_java_output_as_none_and_empty_java_output_is_rejected() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();

        // A version-3 model without `java_output` loads with `None` (unknown).
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 3, "modules": [{"id": ":app", "source_roots": [],
                "compilations": [{"name": "main", "source_roots": [], "scopes": []}]}]}"#,
        )
        .unwrap();
        let loaded = load_project_config(dir.path()).unwrap().unwrap();
        assert!(!loaded.from_newer_schema());
        assert_eq!(loaded.modules[0].compilations[0].java_output, None);

        // A current-version model preserves `java_output`.
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            format!(
                r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [{{"id": ":app", "source_roots": [],
                "compilations": [{{"name": "main", "source_roots": [], "scopes": [],
                  "java_output": "/tmp/app/target/classes"}}]}}]}}"#
            ),
        )
        .unwrap();
        let loaded = load_project_config(dir.path()).unwrap().unwrap();
        assert_eq!(
            loaded.modules[0].compilations[0].java_output.as_deref(),
            Some("/tmp/app/target/classes")
        );

        // An empty `java_output` is rejected by model validation.
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            format!(
                r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [{{"id": ":app", "source_roots": [],
                "compilations": [{{"name": "main", "source_roots": [], "scopes": [],
                  "java_output": ""}}]}}]}}"#
            ),
        )
        .unwrap();
        let err = load_project_config(dir.path()).unwrap_err();
        assert!(
            err.to_string()
                .contains("invalid compilation path or archive reference"),
            "{err}"
        );
    }
}
