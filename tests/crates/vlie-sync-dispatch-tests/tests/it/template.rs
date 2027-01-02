// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-6223: a worktree whose build files match a synced sibling takes its
//! project model from the sibling's template, with no build tool run.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::Value;
use vlie_sync_dispatch::sync::capture::{CapturedModel, load_captured, write_captured};
use vlie_sync_dispatch::{ModelSyncOutcome, SyncCheckMode, SyncOptions};

use crate::freshness::{FixtureSync, failed, successful};

/// A repository with its main worktree and one linked worktree, the user
/// cache and trust list they share, and the log of build-tool runs.
struct Repository {
    _dir: tempfile::TempDir,
    base: PathBuf,
    main: PathBuf,
    linked: PathBuf,
    fixture: FixtureSync,
}

impl Repository {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("the fixture holds");
        let base = dir.path().canonicalize().expect("the fixture holds");
        let (main, linked) = (base.join("main"), base.join("linked"));
        let git = main.join(".git");
        let private = git.join("worktrees/linked");
        for dir in [&git.join("objects"), &git.join("refs"), &private, &linked] {
            fs::create_dir_all(dir).expect("the fixture holds");
        }
        write(&git.join("HEAD"), "ref: refs/heads/main\n");
        write(&private.join("HEAD"), "ref: refs/heads/linked\n");
        write(&private.join("commondir"), "../..\n");
        write(
            &linked.join(".git"),
            &format!("gitdir: {}\n", private.display()),
        );
        let repository = Self {
            _dir: dir,
            base,
            main,
            linked,
            fixture: FixtureSync::default(),
        };
        for root in [&repository.main, &repository.linked] {
            vlie_sync_dispatch::trust_workspace_in(root, Some(&repository.base.join("trust")))
                .expect("the fixture holds");
        }
        repository
    }

    /// Write `content` to `rel` in both worktrees.
    fn write_both(&self, rel: &str, content: &str) {
        write(&self.main.join(rel), content);
        write(&self.linked.join(rel), content);
    }

    fn options(&self, root: &Path) -> SyncOptions {
        SyncOptions::new(root.to_path_buf())
            .with_trust_config_dir(self.base.join("trust"))
            .with_cache_root(self.base.join("cache"))
    }

    fn sync(&self, root: &Path) {
        self.fixture
            .sync(root, &self.options(root))
            .expect("the fixture holds");
    }

    fn check(&self, root: &Path) -> ModelSyncOutcome {
        self.fixture
            .ensure_model_current(
                root,
                &self.options(root),
                SyncCheckMode::AutoSyncIncludingFirst,
            )
            .expect("a trusted worktree's check answers")
    }

    fn run_count(&self) -> usize {
        self.fixture.gradle_runs() + self.fixture.maven_runs()
    }

    /// The template files stored for the repository.
    fn template_files(&self) -> Vec<PathBuf> {
        let listed = |dir: PathBuf| {
            fs::read_dir(dir)
                .into_iter()
                .flatten()
                .map(|entry| entry.expect("the fixture holds").path())
        };
        listed(self.base.join("cache/repos"))
            .flat_map(|group| listed(group.join("models")))
            .collect()
    }

    /// The templates stored for the repository.
    fn templates(&self) -> Vec<String> {
        self.template_files()
            .into_iter()
            .map(|file| fs::read_to_string(file).expect("the fixture holds"))
            .collect()
    }

    /// Whether a check of the linked worktree, with no model, reuses a
    /// template rather than run the build.
    fn linked_reuses(&self) -> bool {
        let _ = fs::remove_dir_all(self.linked.join(".vlie"));
        let before = self.run_count();
        assert_eq!(
            self.check(&self.linked),
            ModelSyncOutcome::FirstSynced {
                modules: self.module_count()
            }
        );
        self.run_count() == before
    }

    fn module_count(&self) -> usize {
        model(&self.main)["modules"]
            .as_array()
            .expect("the fixture holds")
            .len()
    }

    /// No stored template names either worktree's root.
    fn assert_templates_name_no_root(&self) {
        for template in self.templates() {
            for root in [&self.main, &self.linked] {
                assert!(
                    !template.contains(root.to_str().expect("the fixture holds")),
                    "{template}"
                );
            }
        }
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().expect("the fixture holds")).expect("the fixture holds");
    fs::write(path, content).expect("the fixture holds");
}

/// The model of `root` without the time of its sync.
fn model(root: &Path) -> Value {
    let text = fs::read_to_string(root.join(".vlie/project.json")).expect("the fixture holds");
    let mut model: Value = serde_json::from_str(&text).expect("the fixture holds");
    model
        .as_object_mut()
        .expect("the fixture holds")
        .remove("synced_at");
    model
}

/// A stand-in Gradle that reports one module with a source root, a generated
/// root it writes, an output directory, a checked-in jar and a jar outside
/// the worktrees.
fn gradle_build(repository: &Repository) {
    let shared = repository.base.join("shared.jar");
    write(&shared, "jar");
    repository.write_both("settings.gradle.kts", "rootProject.name = \"app\"\n");
    repository.write_both("build.gradle.kts", "plugins { java }\n");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    repository.write_both("libs/local.jar", "jar");
    for root in [&repository.main, &repository.linked] {
        let archive = |name: &str, path: &Path| {
            serde_json::json!({
                "id": name, "group": "g", "artifact": name, "version": "1",
                "path": path, "scope": "compile", "direct": true,
            })
        };
        let local = root.join("libs/local.jar");
        let model = serde_json::json!({
            "version": 3, "build_system": "gradle", "synced_at": "2026-01-01T00:00:00Z",
            "jar_pool": [archive("local", &local), archive("shared", &shared)],
            "modules": [{"id": ":", "path": ".",
                "dependency_refs": [{"ref": 0, "scope": "compile"}, {"ref": 1, "scope": "compile"}],
                "source_roots": [{"path": "src/main/java", "kind": "main", "language": "java"},
                    {"path": "build/generated/java", "kind": "main", "language": "java", "generated": true}],
                "compilations": [{"name": "main", "source_roots": ["src/main/java", "build/generated/java"],
                    "scopes": ["compile"], "java_output": root.join("build/classes/java/main"),
                    "java_compiler_args": ["-processorpath", format!("{}:{}", local.display(), shared.display())]}]
            }]
        });
        repository.fixture.gradle(
            root,
            |request| {
                let generated = request
                    .current_dir
                    .as_ref()
                    .unwrap()
                    .join("build/generated/java/G.java");
                write(&generated, "class G {}\n");
                Ok(successful())
            },
            &model.to_string(),
        );
    }
}

#[test]
fn a_sibling_with_the_same_maven_build_runs_no_maven() {
    let repository = Repository::new();
    repository.write_both("pom.xml", "<project/>");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    for root in [&repository.main, &repository.linked] {
        repository.fixture.maven(root, |_| Ok(successful()), &["."]);
    }
    repository.sync(&repository.main);
    let runs = repository.run_count();

    assert_eq!(
        repository.check(&repository.linked),
        ModelSyncOutcome::FirstSynced { modules: 1 }
    );
    assert_eq!(repository.run_count(), runs, "Maven ran again");
    assert_eq!(
        repository.check(&repository.linked),
        ModelSyncOutcome::Current
    );

    let reused = model(&repository.linked);
    repository.sync(&repository.linked);
    assert_eq!(reused, model(&repository.linked));
    repository.assert_templates_name_no_root();
}

#[test]
fn a_sibling_with_the_same_gradle_build_runs_no_gradle_until_a_build_file_changes() {
    let repository = Repository::new();
    gradle_build(&repository);
    repository.sync(&repository.main);
    // The generated sources a worktree has once it was built.
    write(
        &repository.linked.join("build/generated/java/G.java"),
        "class G {}\n",
    );

    assert_eq!(
        repository.check(&repository.linked),
        ModelSyncOutcome::FirstSynced { modules: 1 }
    );
    assert_eq!(repository.run_count(), 1, "Gradle ran again");
    let reused = model(&repository.linked);
    let text = reused.to_string();
    assert!(
        !text.contains(repository.main.to_str().expect("the fixture holds")),
        "{text}"
    );
    repository.sync(&repository.linked);
    assert_eq!(reused, model(&repository.linked));
    assert_eq!(repository.run_count(), 2);
    assert_eq!(repository.templates().len(), 1);

    let build_file = repository.linked.join("build.gradle.kts");
    write(&build_file, "plugins { java }\n// changed\n");
    assert_eq!(
        repository.check(&repository.linked),
        ModelSyncOutcome::Synced { modules: 1 }
    );
    assert_eq!(repository.run_count(), 3);
    assert_eq!(repository.templates().len(), 2);
    repository.assert_templates_name_no_root();

    // Back to the files the first template was built from: no build runs.
    write(&build_file, "plugins { java }\n");
    assert_eq!(
        repository.check(&repository.linked),
        ModelSyncOutcome::Synced { modules: 1 }
    );
    assert_eq!(repository.run_count(), 3);
}

/// A template is not materialized where generated sources are absent or the
/// source layout differs, another `.vlie.toml` is another fingerprint, and
/// `--resync` asks for the build.
#[test]
fn a_template_a_worktree_cannot_take_falls_back_to_a_sync() {
    let repository = Repository::new();
    gradle_build(&repository);
    repository.sync(&repository.main);
    let linked = &repository.linked;
    let first = ModelSyncOutcome::FirstSynced { modules: 1 };
    let forget = || fs::remove_dir_all(linked.join(".vlie")).expect("the fixture holds");

    // No generated sources yet.
    assert_eq!(repository.check(linked), first);
    assert_eq!(repository.run_count(), 2);

    // A source directory the template's checkout doesn't have.
    forget();
    fs::create_dir_all(linked.join("src/main/kotlin")).expect("the fixture holds");
    assert_eq!(repository.check(linked), first);
    assert_eq!(repository.run_count(), 3);

    forget();
    let mut options = repository.options(linked);
    options.resync = true;
    let outcome = repository.fixture.ensure_model_current(
        linked,
        &options,
        SyncCheckMode::AutoSyncIncludingFirst,
    );
    assert_eq!(outcome.expect("the fixture holds"), first);
    assert_eq!(repository.run_count(), 4);

    forget();
    write(
        &linked.join(".vlie.toml"),
        "[project]\njava_version = \"17\"\n",
    );
    assert_eq!(repository.check(linked), first);
    assert_eq!(repository.run_count(), 5);
}

/// Script the Gradle model report in both worktrees, substituting their
/// actual paths and reproducing any output the extraction creates.
fn gradle_reports(
    repository: &Repository,
    before: impl Fn(&Path) + Copy + Send + Sync + 'static,
    model: &str,
) {
    repository.write_both("settings.gradle.kts", "rootProject.name = \"app\"\n");
    repository.write_both("build.gradle.kts", "plugins { java }\n");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    for root in [&repository.main, &repository.linked] {
        let report = model.replace("$PWD", root.to_str().expect("fixture path"));
        repository.fixture.gradle(
            root,
            move |request| {
                before(request.current_dir.as_ref().unwrap());
                Ok(successful())
            },
            &report,
        );
    }
}

const OUTPUTS: [(&str, &str); 2] = [
    ("lib/build/libs/lib.jar", "jar"),
    ("lib/build/classes/groovy/main/G.class", "class"),
];

/// Two modules: `:app` compiles against the classes and the jar of `:lib`,
/// which also has classes of a compiler Vlie doesn't analyze.
fn two_modules(repository: &Repository) {
    repository.write_both("lib/src/main/java/L.java", "class L {}\n");
    repository.write_both("app/src/main/java/M.java", "class M {}\n");
    let model = r#"{"version":3,"build_system":"gradle",
"jar_pool":[{"id":"lib","group":"g","artifact":"lib","version":"1","path":"$PWD/lib/build/libs/lib.jar","scope":"compile","direct":true}],
"modules":[
{"id":":lib","path":"lib","source_roots":[{"path":"lib/src/main/java","kind":"main","language":"java"}],
"compilations":[{"name":"main","source_roots":["lib/src/main/java"],"scopes":["compile"],
"java_output":"$PWD/lib/build/classes/java/main",
"other_outputs":[{"compiler":"groovyc","path":"$PWD/lib/build/classes/groovy/main"}]}]},
{"id":":app","path":"app","source_roots":[{"path":"app/src/main/java","kind":"main","language":"java"}],
"module_deps":[{"id":":lib"}],"dependency_refs":[{"ref":0,"scope":"compile"}],
"compilations":[{"name":"main","source_roots":["app/src/main/java"],"scopes":["compile"],
"java_output":"$PWD/app/build/classes/java/main",
"classpath":[{"module":":lib","compilation":"main"},{"ref":0}]}]}]}"#;
    gradle_reports(
        repository,
        |root| {
            // A checkout with obstructed outputs can still yield a model. The
            // template fallback must run extraction even when an output is blocked.
            for (path, content) in OUTPUTS {
                let path = root.join(path);
                let _ = fs::create_dir_all(path.parent().unwrap());
                let _ = fs::write(path, format!("{content}\n"));
            }
        },
        model,
    );
}

fn build_outputs(root: &Path) {
    let _ = fs::remove_dir_all(root.join("lib/build"));
    for (path, content) in OUTPUTS {
        write(&root.join(path), content);
    }
}

#[test]
fn a_template_stores_checkout_paths_relative_and_rebases_module_outputs() {
    let repository = Repository::new();
    two_modules(&repository);
    repository.sync(&repository.main);

    let template: Value =
        serde_json::from_str(&repository.templates()[0]).expect("the fixture holds");
    let stored = &template["model"];
    assert_eq!(stored["jar_pool"][0]["path"], "lib/build/libs/lib.jar");
    let lib = &stored["modules"][0]["compilations"][0];
    assert_eq!(lib["java_output"], "lib/build/classes/java/main");
    assert_eq!(
        lib["other_outputs"][0]["path"],
        "lib/build/classes/groovy/main"
    );

    build_outputs(&repository.linked);
    assert!(repository.linked_reuses());
    let reused = model(&repository.linked);
    repository.sync(&repository.linked);
    assert_eq!(reused, model(&repository.linked));
}

/// A required archive or class directory that is absent, or is another kind
/// of file, and an output that leads out of the worktree, each fall back to
/// a sync.
#[test]
fn a_checkout_lacking_what_the_model_reads_runs_the_build() {
    let repository = Repository::new();
    two_modules(&repository);
    let linked = &repository.linked;
    let jar = linked.join(OUTPUTS[0].0);
    let classes = linked.join("lib/build/classes/groovy/main");
    let elsewhere = repository.base.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("the fixture holds");
    let breaks: [&dyn Fn(); 6] = [
        &|| fs::remove_file(&jar).expect("the fixture holds"),
        &|| {
            fs::remove_file(&jar).expect("the fixture holds");
            write(&jar.join("entry"), "x");
        },
        &|| fs::remove_dir_all(&classes).expect("the fixture holds"),
        &|| {
            fs::remove_dir_all(&classes).expect("the fixture holds");
            write(&classes, "x");
        },
        &|| {
            fs::remove_file(classes.join("G.class")).expect("the fixture holds");
            symlink(repository.base.join("nowhere"), classes.join("G.class"))
                .expect("the fixture holds");
        },
        &|| {
            symlink(&elsewhere, linked.join("lib/build/classes/java")).expect("the fixture holds");
        },
    ];
    repository.sync(&repository.main);
    build_outputs(linked);
    assert!(repository.linked_reuses(), "an intact checkout takes it");
    for (case, broken) in breaks.iter().enumerate() {
        repository.sync(&repository.main);
        build_outputs(linked);
        broken();
        assert!(!repository.linked_reuses(), "case {case}");
    }
}

#[test]
fn a_build_that_writes_through_a_link_out_of_its_checkout_is_not_shared() {
    let repository = Repository::new();
    two_modules(&repository);
    let elsewhere = repository.base.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("the fixture holds");
    fs::create_dir_all(repository.main.join("app")).expect("the fixture holds");
    symlink(&elsewhere, repository.main.join("app/build")).expect("the fixture holds");
    repository.sync(&repository.main);
    let kept: Vec<_> = repository.template_files();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0].extension().and_then(|e| e.to_str()),
        Some("checkout-dependent")
    );
    build_outputs(&repository.linked);
    assert!(!repository.linked_reuses());
    // The linked worktree's own output is inside it; the verdict stays.
    assert!(!repository.linked_reuses());
}

/// A module under `src/` is found through the model alone, so a change to its
/// build file leaves the fingerprint and not the model's build-file hashes.
#[test]
fn a_build_file_only_the_model_names_invalidates_the_template() {
    let repository = Repository::new();
    repository.write_both("src/tools/build.gradle.kts", "plugins { java }\n");
    gradle_reports(
        &repository,
        |_| {},
        r#"{"version":3,"build_system":"gradle",
"modules":[{"id":":tools","path":"src/tools","source_roots":[]}]}"#,
    );
    repository.sync(&repository.main);
    assert!(repository.linked_reuses());
    repository.sync(&repository.main);
    write(
        &repository.linked.join("src/tools/build.gradle.kts"),
        "plugins { java }\n// changed\n",
    );
    assert!(!repository.linked_reuses());
}

#[test]
fn an_unreadable_or_invalid_template_runs_the_build() {
    let repository = Repository::new();
    gradle_build(&repository);
    repository.sync(&repository.main);
    write(
        &repository.linked.join("build/generated/java/G.java"),
        "class G {}\n",
    );
    let file = repository.template_files().remove(0);
    let valid = fs::read_to_string(&file).expect("the fixture holds");
    let mut duplicated: Value = serde_json::from_str(&valid).expect("the fixture holds");
    let modules = duplicated["model"]["modules"]
        .as_array_mut()
        .expect("the fixture holds");
    modules.push(modules[0].clone());
    for broken in ["not json".to_owned(), duplicated.to_string()] {
        repository.sync(&repository.main);
        fs::write(&file, broken).expect("the fixture holds");
        assert!(!repository.linked_reuses());
    }
}

#[test]
fn an_incomplete_model_and_one_whose_settings_changed_are_not_stored() {
    for (change_settings, modules, failed) in [
        (
            false,
            r#"{"id":":","source_roots":[],"unresolved_dependencies":["g:a:1"]}"#,
            "",
        ),
        (
            false,
            "",
            r#"{"path":".","error":"x","unresolved_only":false}"#,
        ),
        (true, "", ""),
    ] {
        let repository = Repository::new();
        gradle_reports(
            &repository,
            move |root| {
                if change_settings {
                    write(&root.join(".vlie.toml"), "[project]\n");
                }
            },
            &format!(
                r#"{{"version":3,"build_system":"gradle","modules":[{modules}],"failed_builds":[{failed}]}}"#
            ),
        );
        repository.sync(&repository.main);
        assert_eq!(repository.template_files(), Vec::<PathBuf>::new());
    }
}

#[test]
fn sync_settings_distinguish_templates_from_overrides() {
    let repository = Repository::new();
    gradle_build(&repository);
    let mut options = repository.options(&repository.main);
    options
        .settings
        .gradle
        .properties
        .insert("feature".into(), "override".into());
    repository.fixture.sync(&repository.main, &options).unwrap();
    assert_eq!(repository.template_files().len(), 1);
    assert!(!repository.linked_reuses());
    assert_eq!(repository.template_files().len(), 2);
}

/// A model taken from a template stands for a sync, so the failure recorded
/// before it no longer describes this worktree.
#[test]
fn a_reused_template_ends_an_earlier_failure() {
    let repository = Repository::new();
    let linked = &repository.linked;
    repository.write_both("pom.xml", "<project/>");
    repository
        .fixture
        .maven(linked, |_| Ok(failed("broken")), &["."]);
    assert!(matches!(
        repository.check(linked),
        ModelSyncOutcome::SyncFailed { .. }
    ));
    assert!(
        vlie_sync_dispatch::sync::inspect_model(linked)
            .last_sync_failure
            .is_some()
    );

    repository
        .fixture
        .maven(&repository.main, |_| Ok(successful()), &["."]);
    repository.sync(&repository.main);
    let runs = repository.run_count();
    assert_eq!(
        repository.check(linked),
        ModelSyncOutcome::FirstSynced { modules: 1 }
    );
    assert_eq!(repository.run_count(), runs, "Maven ran again");
    assert_eq!(
        vlie_sync_dispatch::sync::inspect_model(linked).last_sync_failure,
        None
    );
}

#[test]
fn an_untrusted_or_canceled_check_takes_no_template() {
    let repository = Repository::new();
    gradle_reports(
        &repository,
        |_| {},
        r#"{"version":3,"build_system":"gradle","modules":[]}"#,
    );
    repository.sync(&repository.main);
    let linked = &repository.linked;
    let check = |options: SyncOptions| {
        repository
            .fixture
            .ensure_model_current(linked, &options, SyncCheckMode::AutoSyncIncludingFirst)
            .expect("the check answers")
    };

    let canceled = repository
        .options(linked)
        .cancellable(Arc::new(AtomicBool::new(true)));
    assert!(matches!(
        check(canceled),
        ModelSyncOutcome::SyncFailed { .. }
    ));

    vlie_sync_dispatch::revoke_workspace_in(linked, Some(&repository.base.join("trust")))
        .expect("the fixture holds");
    assert!(matches!(
        check(repository.options(linked)),
        ModelSyncOutcome::UntrustedUnsynced { .. }
    ));
    assert!(!linked.join(".vlie/project.json").exists());
    assert_eq!(repository.run_count(), 1);
}

/// A reused model keeps the worktree's working set and drops the diagnostics
/// captured for the model before it, unless capture is off; a record that
/// can't be dropped runs the build.
#[test]
fn a_reused_model_keeps_the_working_set_and_no_stale_diagnostics() {
    let repository = Repository::new();
    gradle_reports(
        &repository,
        |_| {},
        r#"{"version":3,"build_system":"gradle","modules":[]}"#,
    );
    repository.sync(&repository.main);
    let linked = &repository.linked;
    repository.check(linked);
    let model_file = linked.join(".vlie/project.json");
    let mut with_working_set: Value =
        serde_json::from_str(&fs::read_to_string(&model_file).expect("the fixture holds"))
            .expect("the fixture holds");
    with_working_set["working_set"] = serde_json::json!([":app"]);
    fs::write(&model_file, with_working_set.to_string()).expect("the fixture holds");

    let captured = linked.join(".vlie/captured.json");
    let mut change = 0;
    let mut reuse_after_a_change = || {
        change += 1;
        repository.write_both(
            "build.gradle.kts",
            &format!("plugins {{ java }} // {change}\n"),
        );
        repository.sync(&repository.main);
        let before = repository.run_count();
        assert_eq!(
            repository.check(linked),
            ModelSyncOutcome::Synced { modules: 0 }
        );
        repository.run_count() == before
    };

    let stale = CapturedModel::without_plugin(None, "earlier".into());
    write_captured(linked, &stale).expect("the fixture holds");
    assert!(reuse_after_a_change());
    assert!(!captured.exists());
    assert_eq!(model(linked)["working_set"], serde_json::json!([":app"]));

    write_captured(linked, &CapturedModel::disabled(None)).expect("the fixture holds");
    assert!(reuse_after_a_change());
    assert!(load_captured(linked).is_some_and(|c| c.disabled));

    fs::remove_file(&captured).expect("the fixture holds");
    fs::create_dir(&captured).expect("the fixture holds");
    assert!(!reuse_after_a_change());
}

#[test]
fn a_changed_pom_runs_maven_and_stores_a_second_template() {
    let repository = Repository::new();
    repository.write_both("pom.xml", "<project/>");
    repository.write_both("lib/pom.xml", "<project/>");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    repository.write_both("lib/src/main/java/L.java", "class L {}\n");
    for root in [&repository.main, &repository.linked] {
        repository
            .fixture
            .maven(root, |_| Ok(successful()), &[".", "lib"]);
    }
    repository.sync(&repository.main);
    assert!(repository.linked_reuses());
    assert_eq!(repository.templates().len(), 1);

    write(
        &repository.linked.join("lib/pom.xml"),
        "<project><!-- changed --></project>",
    );
    assert!(!repository.linked_reuses());
    assert_eq!(repository.templates().len(), 2);
    repository.assert_templates_name_no_root();
}

/// REQ-0678, REQ-6223: reusing a sibling worktree's template does not launch a
/// build tool, so `SyncOptions::with_on_start` stays silent.
#[test]
fn template_reuse_keeps_on_start_hook_silent() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let repository = Repository::new();
    repository.write_both("pom.xml", "<project/>");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    for root in [&repository.main, &repository.linked] {
        repository.fixture.maven(root, |_| Ok(successful()), &["."]);
    }
    repository.sync(&repository.main);

    let starts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&starts);
    let options = repository
        .options(&repository.linked)
        .with_on_start(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
    let outcome = repository
        .fixture
        .ensure_model_current(
            &repository.linked,
            &options,
            SyncCheckMode::AutoSyncIncludingFirst,
        )
        .expect("template reuse succeeds");
    assert!(matches!(outcome, ModelSyncOutcome::FirstSynced { .. }));
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert_eq!(repository.run_count(), 1);
}
