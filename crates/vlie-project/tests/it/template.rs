// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-6223: a worktree whose build files match a synced sibling takes its
//! project model from the sibling's template, with no build tool run.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use vlie_project::{ModelSyncOutcome, SyncCheckMode, SyncOptions, ensure_model_current, sync};

use crate::support::{line_count, maven_wrapper, write_script};

/// A repository with its main worktree and one linked worktree, the user
/// cache and trust list they share, and the log of build-tool runs.
struct Repository {
    _dir: tempfile::TempDir,
    base: PathBuf,
    main: PathBuf,
    linked: PathBuf,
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
        };
        for root in [&repository.main, &repository.linked] {
            vlie_project::trust_workspace_in(root, Some(&repository.base.join("trust")))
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
        sync(root, &self.options(root)).expect("the fixture holds");
    }

    fn check(&self, root: &Path) -> ModelSyncOutcome {
        ensure_model_current(
            root,
            &self.options(root),
            SyncCheckMode::AutoSyncIncludingFirst,
        )
        .expect("a trusted worktree's check answers")
    }

    fn runs(&self) -> PathBuf {
        self.base.join("runs")
    }

    fn run_count(&self) -> usize {
        line_count(&self.runs())
    }

    /// The templates stored for the repository.
    fn templates(&self) -> Vec<String> {
        fs::read_dir(self.base.join("cache/repos"))
            .expect("the fixture holds")
            .flat_map(|group| {
                fs::read_dir(group.expect("the fixture holds").path().join("models"))
                    .expect("the fixture holds")
            })
            .map(|file| {
                fs::read_to_string(file.expect("the fixture holds").path())
                    .expect("the fixture holds")
            })
            .collect()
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
    let script = format!(
        r#"case "$*" in *vlieProjectModel*) ;; *) exit 0;; esac
echo x >> '{runs}'
mkdir -p .vlie build/generated/java
echo 'class G {{}}' > build/generated/java/G.java
dep() {{ echo "{{\"id\":\"$1\",\"group\":\"g\",\"artifact\":\"$1\",\"version\":\"1\",\"path\":\"$2\",\"scope\":\"compile\",\"direct\":true}}"; }}
cat > .vlie/sync-output.json <<MODEL
{{"version":3,"build_system":"gradle","synced_at":"2026-01-01T00:00:00Z",
"jar_pool":[$(dep local "$PWD/libs/local.jar"),$(dep shared '{shared}')],
"modules":[{{"id":":","path":".",
"dependency_refs":[{{"ref":0,"scope":"compile"}},{{"ref":1,"scope":"compile"}}],
"source_roots":[{{"path":"src/main/java","kind":"main","language":"java"}},
{{"path":"build/generated/java","kind":"main","language":"java","generated":true}}],
"compilations":[{{"name":"main",
"source_roots":["src/main/java","build/generated/java"],
"scopes":["compile"],"java_output":"$PWD/build/classes/java/main",
"java_compiler_args":["-processorpath","$PWD/libs/local.jar:{shared}"]}}]}}]}}
MODEL
"#,
        runs = repository.runs().display(),
        shared = shared.display(),
    );
    for root in [&repository.main, &repository.linked] {
        write_script(&root.join("gradlew"), &script);
    }
}

#[test]
fn a_sibling_with_the_same_maven_build_runs_no_maven() {
    let repository = Repository::new();
    repository.write_both("pom.xml", "<project/>");
    repository.write_both("src/main/java/A.java", "class A {}\n");
    for root in [&repository.main, &repository.linked] {
        maven_wrapper(root, &repository.runs(), "", &["."]);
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
    let outcome = ensure_model_current(linked, &options, SyncCheckMode::AutoSyncIncludingFirst);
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
