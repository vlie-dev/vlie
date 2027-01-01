// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Best-effort `vlie sync` invocation for a downloaded project.
//!
//! Real dependency resolution needs Gradle/Maven's own dependency graph, not
//! just the local JDK/Kotlin stdlib — without it, every third-party import
//! (error-prone, jspecify, …) is a permanent false positive. This runs the
//! same `vlie_sync_dispatch::sync` a real user invokes via `vlie sync`, writing
//! `.vlie/project.json` at the repo root — exactly where `vlie check` runs
//! (see [`super`]), since `vlie_sync_dispatch::load_project_config` only
//! checks the exact directory it's given.
//!
//! A sync can still fail: a Gradle or Maven version or plugin incompatibility
//! fails it even though every corpus project builds with one of the two.
//! Sync failures are reported and skipped, not fatal — the check still runs
//! with whatever classpath is available (JDK/Kotlin-stdlib only, same as
//! today).

use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::projects::Project;

/// The fingerprint of the code that writes the model, which `build.rs`
/// computes over the sync's sources.
const SYNC_FINGERPRINT: &str = env!("VLIE_CORPUS_SYNC_FINGERPRINT");

/// Runs `vlie sync` against `repo_dir` (the full downloaded repo) unless the
/// sync built now already wrote a model whose archives all exist. Returns
/// `Ok` if a project.json is available (freshly synced or already present)
/// afterward, holding the error when refreshing a stale model failed and the
/// last one stays in use. Otherwise returns the error the sync gave, so a
/// report can say why the project was checked without a classpath.
pub(crate) fn ensure_synced(
    project: &Project,
    repo_dir: &Path,
    resync: bool,
) -> Result<Option<String>, vlie_sync_dispatch::SyncError> {
    // The Gradle/Maven wrapper commands run with `current_dir` set to the
    // project (or module) root; a relative `repo_dir` would then have the
    // wrapper's own relative executable path resolve against that new cwd
    // instead of this process's original one.
    let repo_dir = &repo_dir
        .canonicalize()
        .unwrap_or_else(|_| repo_dir.to_path_buf());
    // A sync that half-succeeded writes a `project.json` naming a handful of
    // jars, and is then never retried — the file's presence is the only test.
    // spring-framework sat at 51 archives for 1.5M lines that way, against
    // jenkins' 237 for 371k, and a missing dependency is a permanent false
    // positive rather than a visible failure. `resync` re-runs the build
    // system, reusing nothing an earlier sync left, so a partial resolution
    // can be replaced by a real one.
    //
    // A model is also stale once an archive it names is gone: the build
    // tools' caches (`~/.m2/repository`, `~/.gradle/caches`) are pruned and
    // cleared independently of the corpus, and a model naming deleted jars
    // gives the oracle and `vlie check` a classpath with holes — on one
    // machine 617 of elasticsearch's 797 archives and 400 of spring's 516.
    // Syncing again downloads them, because the build resolves them anew.
    // A class directory inside the project is another module's output, which
    // exists only once that module is built, so it says nothing of the caches.
    //
    // A model is stale, too, once the sync that wrote it has changed: a model
    // an older sync wrote lacks what the current one records, such as the
    // processor path, and the oracle would measure Vlie against it silently.
    //
    // Each of those syncs again as `vlie sync --resync` does, so the
    // interrupted output of an earlier run can't stand in for a new one.
    let plain = sync_options(project, repo_dir);
    let from_scratch = plain.clone().resync();
    let synced = |options| sync_and_stamp(project, options).map(|()| None);
    if resync {
        return synced(&from_scratch);
    }
    match vlie_sync_dispatch::load_project_config(repo_dir) {
        Ok(None) => synced(&plain),
        Err(e) => {
            let _ = writeln!(
                std::io::stdout(),
                "{}'s model doesn't load ({e}); syncing again",
                project.name
            );
            synced(&from_scratch)
        }
        Ok(Some(_)) if !synced_by(repo_dir, &project_stamp(project)) => {
            let _ = writeln!(
                std::io::stdout(),
                "{} was synced by an older sync; syncing again",
                project.name
            );
            synced(&from_scratch)
        }
        Ok(Some(config)) => {
            let missing = missing_archives(&config, repo_dir);
            if missing.is_empty() {
                return Ok(refresh_if_stale(project, repo_dir));
            }
            let _ = writeln!(
                std::io::stdout(),
                "{}'s model names {} archive(s) that no longer exist, such as {}; syncing again",
                project.name,
                missing.len(),
                missing[0]
            );
            synced(&from_scratch)
        }
    }
}

/// The options every corpus sync of `repo_dir` runs with. The harness
/// downloaded the project at a pinned commit to build it, so it vouches for
/// the root itself and needs no entry in the user's trust list.
fn sync_options(project: &Project, repo_dir: &Path) -> vlie_sync_dispatch::SyncOptions {
    let mut options = vlie_sync_dispatch::SyncOptions::new(repo_dir.to_path_buf())
        .with_trust_policy(vlie_sync_dispatch::TrustPolicy::ClientTrusted)
        .with_progress(log_line);
    for property in project.build_properties {
        let properties = options.settings.properties_mut(property.tool);
        properties.insert(property.name.to_owned(), property.value.to_owned());
    }
    options
}

/// Catalog settings are part of the model's identity, including on an
/// unchanged checkout. Keep existing stamps for projects with no properties.
fn project_stamp(project: &Project) -> String {
    if project.build_properties.is_empty() {
        return SYNC_FINGERPRINT.to_owned();
    }
    let properties = format!("{:?}", project.build_properties);
    let digest = xxhash_rust::xxh3::xxh3_128(properties.as_bytes());
    format!("{SYNC_FINGERPRINT}:{digest:032x}")
}

/// Syncs `repo_dir` again when a build file changed since the model there
/// was written, as `vlie check` itself would before answering (REQ-0678).
///
/// The harness does it here, in the serial preparation, and runs each check
/// with `--no-sync`: the checks run several at once, and a check that found
/// stale hashes would either refuse, having no trust of its own, or start a
/// build beside another project's (REQ-3751). A refresh that fails leaves
/// the last model, which the check then answers from, and returns the error,
/// as does every later call while the build files are unchanged (REQ-7925).
fn refresh_if_stale(project: &Project, repo_dir: &Path) -> Option<String> {
    use vlie_sync_dispatch::ModelSyncOutcome;

    let outcome = vlie_sync_dispatch::ensure_model_current(
        repo_dir,
        &sync_options(project, repo_dir),
        vlie_sync_dispatch::SyncCheckMode::AutoSync,
    );
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(error) => ModelSyncOutcome::SyncFailed {
            stale: Vec::new(),
            error: error.to_string(),
        },
    };
    match outcome {
        ModelSyncOutcome::Current
        | ModelSyncOutcome::NotSynced
        | ModelSyncOutcome::UntrustedUnsynced { .. }
        | ModelSyncOutcome::FirstSynced { .. }
        | ModelSyncOutcome::Skipped(_) => None,
        ModelSyncOutcome::Synced { modules } => {
            let _ = writeln!(
                std::io::stdout(),
                "{}'s build files changed since its sync; synced {modules} module(s) again",
                project.name
            );
            None
        }
        ModelSyncOutcome::SyncFailed { error, .. }
        | ModelSyncOutcome::FailedSyncCached { error, .. } => {
            let _ = writeln!(
                std::io::stderr(),
                "Warning: {}'s build files changed since its sync and syncing again failed, \
                 so it is checked against the last model: {error}",
                project.name
            );
            Some(error)
        }
    }
}

/// Writes one line the sync reported to this command's stderr, where
/// `vlie sync` writes it too: a build run with its seconds, a build phase,
/// or a partial-sync warning.
fn log_line(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// How the console describes a project with a usable model.
pub(super) fn model_status(config: &vlie_sync_dispatch::ProjectConfig) -> &'static str {
    if config.is_complete() {
        "synced"
    } else {
        "partly synced"
    }
}

/// Runs the sync `options` describe and stamps the model it writes with
/// `project_stamp(project)`. The stamp is removed first, and a resync discards
/// the stale model itself, so a failed sync leaves neither behind for the
/// check run to misread as a current synced model. The sync prints nothing
/// itself; each build run, build phase and partial-sync warning it reports
/// goes to the progress sink `options` carry.
fn sync_and_stamp(
    project: &Project,
    options: &vlie_sync_dispatch::SyncOptions,
) -> Result<(), vlie_sync_dispatch::SyncError> {
    let repo_dir = options.project_dir.as_path();
    let _ = std::fs::remove_file(stamp_path(repo_dir));
    for property in project.build_properties {
        log_line(&format!(
            "{:?} {}={} ({})",
            property.tool, property.name, property.value, property.reason
        ));
    }
    match vlie_sync_dispatch::sync(repo_dir, options) {
        Ok(config) => {
            if let Err(e) = std::fs::write(stamp_path(repo_dir), project_stamp(project)) {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: couldn't stamp {}'s model, so it will sync again next time: {e}",
                    project.name
                );
            }
            // Report the archive count, not just the module count: it is the
            // number that says whether dependency resolution actually worked,
            // and it correlates directly with the unresolved-reference rate.
            // A module carries its jars inline or references them in the
            // project's pool, as a Gradle model does; both are entries.
            let jars: usize = config
                .modules
                .iter()
                .map(|m| m.dependencies.len() + m.dependency_refs.len())
                .sum();
            let _ = writeln!(
                std::io::stdout(),
                "{} {}: {} module(s), {} dependency entr(y/ies)",
                project.name,
                model_status(&config),
                config.modules.len(),
                jars
            );
            Ok(())
        }
        Err(e) => {
            let _ = writeln!(
                std::io::stderr(),
                "Warning: vlie sync failed for {}: {e}",
                project.name
            );
            Err(e)
        }
    }
}

/// The file beside the model that names the sync that wrote it. It is the
/// corpus harness's own record, so the product's `project.json` format
/// carries nothing of it.
pub(super) fn stamp_path(repo_dir: &Path) -> PathBuf {
    repo_dir.join(".vlie/corpus-sync.stamp")
}

/// Whether the sync whose fingerprint is `fingerprint` wrote the model in
/// `repo_dir`. A model with no stamp predates the stamp, so it counts as
/// written by another sync.
fn synced_by(repo_dir: &Path, fingerprint: &str) -> bool {
    std::fs::read_to_string(stamp_path(repo_dir)).is_ok_and(|stamp| stamp.trim() == fingerprint)
}

/// Every archive or class directory outside `project` that `config` names
/// and that doesn't exist, from both the inline and the pooled dependency
/// forms, sorted.
fn missing_archives(config: &vlie_sync_dispatch::ProjectConfig, project: &Path) -> Vec<String> {
    let mut missing: Vec<String> = config
        .jar_pool
        .iter()
        .chain(config.modules.iter().flat_map(|m| &m.dependencies))
        .map(|d| Path::new(&d.path))
        .filter(|p| !p.starts_with(project) && !p.exists())
        .map(|p| p.display().to_string())
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects;

    /// REQ-8698: loading a model with a failed Maven module must not
    /// produce the same console summary as a fully resolved build.
    #[test]
    fn a_model_with_failed_builds_is_reported_as_partly_synced() {
        let mut model: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(concat!(
            r#"{"version": 2, "modules": [], "#,
            r#""failed_builds": [{"path": "app", "error": "missing classpath"}]}"#,
        ))
        .unwrap();
        assert_eq!(model_status(&model), "partly synced");
        model.failed_builds.clear();
        assert_eq!(model_status(&model), "synced");
    }

    /// REQ-7057: a deleted archive in a build tool's cache makes the model
    /// stale; an unbuilt module's class directory inside the project doesn't.
    #[test]
    fn a_model_naming_a_deleted_archive_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let project = dir.path().join("project");
        std::fs::create_dir_all(&cache).unwrap();
        let kept = cache.join("kept.jar");
        std::fs::write(&kept, "").unwrap();
        let gone = cache.join("gone.jar");
        let pooled_gone = cache.join("pooled-gone.jar");
        let unbuilt = project.join("other/build/classes/java/main");
        let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(&format!(
            r#"{{"version": 2,
              "jar_pool": [
                {{"id": "g:p:1", "group": "g", "artifact": "p", "version": "1", "path": "{pooled}", "scope": "compile"}},
                {{"id": "other", "group": "", "artifact": "other", "version": "", "path": "{unbuilt}", "scope": "compile"}}],
              "modules": [{{"id": ":a", "source_roots": [],
                "dependencies": [
                  {{"id": "g:k:1", "group": "g", "artifact": "k", "version": "1", "path": "{kept}", "scope": "compile"}},
                  {{"id": "g:g:1", "group": "g", "artifact": "g", "version": "1", "path": "{gone}", "scope": "test"}}]}}]}}"#,
            pooled = pooled_gone.display(),
            unbuilt = unbuilt.display(),
            kept = kept.display(),
            gone = gone.display(),
        ))
        .unwrap();
        assert_eq!(
            missing_archives(&config, &project),
            [
                gone.display().to_string(),
                pooled_gone.display().to_string()
            ]
        );
        std::fs::write(&gone, "").unwrap();
        std::fs::write(&pooled_gone, "").unwrap();
        assert!(missing_archives(&config, &project).is_empty());
    }

    /// REQ-3751, REQ-0678: a stamped model whose build files changed is
    /// synced again here, in the serial preparation, under the harness's own
    /// trust, so the parallel checks find a current model and start no build.
    #[cfg(unix)]
    #[test]
    fn a_stamped_model_with_changed_build_files_is_synced_again_in_preparation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let runs = root.join("runs.txt");
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
        let model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 echo x >> '{}'\n\
                 mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n",
                runs.display()
            ),
        )
        .unwrap();
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        );
        let run_count = || std::fs::read_to_string(&runs).map_or(0, |text| text.lines().count());

        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 1);
        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 1, "an unchanged model is left as it is");

        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n// v2\n").unwrap();
        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 2, "changed build files sync in preparation");
        let model = vlie_sync_dispatch::load_project_config(&root)
            .unwrap()
            .unwrap();
        assert_eq!(
            model.build_files,
            Some(vlie_sync_dispatch::collect_build_file_hashes(
                &root,
                Some(&model)
            )),
            "the check that follows finds the model current"
        );
        assert!(synced_by(&root, SYNC_FINGERPRINT));
    }

    #[test]
    fn catalog_properties_are_routed_to_their_own_tools() {
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        )
        .with_build_properties(&[
            projects::BuildProperty {
                tool: vlie_sync_dispatch::BuildPropertyTool::Maven,
                name: "example.mode",
                value: "maven",
                reason: "Exercise Maven user properties.",
            },
            projects::BuildProperty {
                tool: vlie_sync_dispatch::BuildPropertyTool::Gradle,
                name: "example.mode",
                value: "gradle",
                reason: "Exercise Gradle project properties.",
            },
        ]);
        let settings = sync_options(&project, Path::new(".")).settings;
        assert_eq!(settings.maven.properties["example.mode"], "maven");
        assert_eq!(settings.gradle.properties["example.mode"], "gradle");
        assert!(settings.bazel.targets.is_empty());
        settings.validate().unwrap();
    }

    /// The pinned build reads an untracked `local.properties` unless
    /// `build_release` is set, and then takes these settings as properties.
    #[test]
    fn lets_plot_syncs_without_a_local_properties_file() {
        let project = projects::all().find(|p| p.name == "lets-plot").unwrap();
        let settings = sync_options(project, Path::new(".")).settings;
        let properties: Vec<(&str, &str)> = settings
            .gradle
            .properties
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            properties,
            [
                ("architecture", "x86_64"),
                ("build_release", "true"),
                ("enable_python_package", "false"),
            ]
        );
        settings.validate().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn catalog_properties_reach_gradle_and_invalidate_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            r#"#!/bin/sh
case "$*" in *vlieProjectModel*) ;; *) exit 0;; esac
printf '%s\n' "$*" >> runs.txt
mkdir -p .vlie
printf '%s' '{"version":2,"build_system":"gradle","modules":[]}' > .vlie/sync-output.json
"#,
        )
        .unwrap();
        let project = projects::all().find(|p| p.name == "grpc-java").unwrap();
        ensure_synced(project, &root, false).unwrap();
        ensure_synced(project, &root, false).unwrap();
        std::fs::write(
            root.join("build.gradle"),
            "plugins { id 'java' }\n// changed\n",
        )
        .unwrap();
        ensure_synced(project, &root, false).unwrap();
        let ordinary = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        );
        ensure_synced(&ordinary, &root, false).unwrap();
        let runs = std::fs::read_to_string(root.join("runs.txt")).unwrap();
        let runs: Vec<_> = runs.lines().collect();
        assert_eq!(runs.len(), 3);
        assert!(runs[0].contains("-PskipCodegen=true"));
        assert!(runs[1].contains("-PskipCodegen=true"));
        assert!(runs[0].contains("-PskipAndroid=true"));
        assert!(runs[1].contains("-PskipAndroid=true"));
        assert!(!runs[2].contains("-PskipCodegen"));
        assert!(!runs[2].contains("-PskipAndroid"));
        assert!(synced_by(&root, &project_stamp(&ordinary)));
    }

    /// REQ-7925: a stale model whose refresh fails stays in use, and every
    /// preparation gives the failure, the cached one included.
    #[cfg(unix)]
    #[test]
    fn a_failed_refresh_gives_its_error_and_keeps_the_last_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
        let model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 if [ -f broken ]; then echo '* What went wrong:' >&2; \
                 echo 'script blew up' >&2; exit 1; fi\n\
                 mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n"
            ),
        )
        .unwrap();
        let project = projects::all().next().unwrap();
        assert_eq!(ensure_synced(project, &root, false).unwrap(), None);

        std::fs::write(root.join("broken"), "").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n// v2\n").unwrap();
        for run in ["the failing refresh", "its cached failure"] {
            let error = ensure_synced(project, &root, false).unwrap();
            assert!(
                error.as_ref().is_some_and(|e| e.contains("script blew up")),
                "{run}: {error:?}"
            );
            assert!(
                vlie_sync_dispatch::load_project_config(&root)
                    .unwrap()
                    .is_some()
            );
        }
    }

    /// A model is current only when its stamp names the sync built now; a
    /// missing stamp or another sync's stamp makes it stale.
    #[test]
    fn a_model_stamped_by_another_sync_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        assert!(!synced_by(dir.path(), SYNC_FINGERPRINT));

        std::fs::write(stamp_path(dir.path()), SYNC_FINGERPRINT).unwrap();
        assert!(synced_by(dir.path(), SYNC_FINGERPRINT));

        std::fs::write(stamp_path(dir.path()), "0123456789abcdef").unwrap();
        assert!(!synced_by(dir.path(), SYNC_FINGERPRINT));
    }

    /// A failed resync leaves neither a stale `.vlie/project.json` nor a
    /// stamp on disk, so the check run counts the project as unsynced.
    #[test]
    fn a_failed_resync_removes_a_stale_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version": 2, "modules": []}"#,
        )
        .unwrap();
        std::fs::write(stamp_path(root), SYNC_FINGERPRINT).unwrap();
        let project = Project {
            name: "stale-project",
            repo: "example/stale",
            branch: "main",
            commit: "0000000000000000000000000000000000000000",
            language: projects::Language::Java,
            model: projects::Model::Sync,
            build_properties: &[],
        };
        let result = ensure_synced(&project, root, true);
        assert!(matches!(
            result,
            Err(vlie_sync_dispatch::SyncError::NoBuild)
        ));
        assert!(!root.join(".vlie/project.json").exists());
        assert!(!stamp_path(root).exists());
    }

    /// A single-module Maven project whose `mvnw` is a script that writes an
    /// empty dependency list, answers the run that reads the effective POM
    /// with the module's conventional roots and the compiler's default
    /// execution, and succeeds at the rest.
    #[cfg(unix)]
    fn fake_maven_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        std::fs::create_dir_all(root.join("src/main/java")).unwrap();
        std::fs::write(root.join("src/main/java/A.java"), "class A {}").unwrap();
        let canonical = root.canonicalize().unwrap();
        let canonical = canonical.display();
        std::fs::write(
            root.join("effective-pom.fixture"),
            format!(
                "<project><groupId>x</groupId><artifactId>a</artifactId><version>1</version>\
                 <build><directory>{canonical}/target</directory>\
                 <sourceDirectory>{canonical}/src/main/java</sourceDirectory>\
                 <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
                 <execution><id>default-compile</id><goals><goal>compile</goal></goals>\
                 </execution></executions></plugin></plugins></build></project>"
            ),
        )
        .unwrap();
        let script = root.join("mvnw");
        vlie_test_support::write_executable(
            &script,
            "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\n\
             printf '%s\\n' \"$*\" >> \"$here/runs.txt\"\n\
             case \"$*\" in *dependency:list*) mkdir -p .vlie; \
             echo none > .vlie/dependencies.txt;; esac\n\
             case \"$1\" in help:effective-pom) mkdir -p .vlie; \
             cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; esac\nexit 0\n",
        )
        .unwrap();
        dir
    }

    /// The sync prints nothing itself, so a corpus sync has to hand it the
    /// sink its lines go to: every Maven run and the build phase reach the
    /// sink, in the order the sync made them, and the model is stamped.
    #[cfg(unix)]
    #[test]
    fn a_sync_reports_its_build_runs_to_the_sink() {
        let dir = fake_maven_project();
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        )
        .with_build_properties(&[projects::BuildProperty {
            tool: vlie_sync_dispatch::BuildPropertyTool::Maven,
            name: "example.mode",
            value: "enabled",
            reason: "Exercise Maven user properties in the fixture.",
        }]);
        let (sent, received) = std::sync::mpsc::channel();

        let options = sync_options(&project, dir.path()).with_progress(move |line| {
            let _ = sent.send(line.to_owned());
        });
        sync_and_stamp(&project, &options).unwrap();

        let lines: Vec<String> = received.try_iter().collect();
        let runs: Vec<&String> = lines
            .iter()
            .filter(|line| line.starts_with("Maven run: "))
            .collect();
        assert!(
            runs.first()
                .is_some_and(|run| run.starts_with("Maven run: help:effective-pom")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("Maven build phase: ")),
            "{lines:?}"
        );
        let arguments = std::fs::read_to_string(dir.path().join("runs.txt")).unwrap();
        assert!(!arguments.is_empty());
        assert!(
            arguments
                .lines()
                .all(|line| line.contains("-Dexample.mode=enabled"))
        );
        assert!(synced_by(dir.path(), &project_stamp(&project)));
    }
}
