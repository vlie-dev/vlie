// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the sync tests share: a workspace with a trust list of its own, and
//! shell scripts that stand in for `gradlew` and `mvnw`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use vlie_sync_dispatch::SyncOptions;

/// The model a stand-in Gradle writes for a build with no module.
pub(crate) const EMPTY_GRADLE_MODEL: &str = r#"{"version":2,"build_system":"gradle","modules":[]}"#;

/// A workspace in a temporary directory, with the per-user configuration
/// directory its trust list lives in.
pub(crate) struct Workspace {
    _dir: tempfile::TempDir,
    config: tempfile::TempDir,
    /// The workspace root, canonical.
    pub(crate) root: PathBuf,
}

impl Workspace {
    /// An empty, untrusted workspace.
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temporary workspace directory");
        let root = dir
            .path()
            .canonicalize()
            .expect("the workspace directory resolves");
        Self {
            _dir: dir,
            config: tempfile::tempdir().expect("a temporary configuration directory"),
            root,
        }
    }

    /// An empty workspace whose root is trusted.
    pub(crate) fn trusted() -> Self {
        let workspace = Self::new();
        workspace.trust(&workspace.root);
        workspace
    }

    /// The directory the workspace's trust list lives in.
    pub(crate) fn config_dir(&self) -> &Path {
        self.config.path()
    }

    /// Trust the build root `root` in the workspace's own trust list.
    pub(crate) fn trust(&self, root: &Path) {
        vlie_sync_dispatch::trust_workspace_in(root, Some(self.config_dir()))
            .expect("the grant is written to the test's trust list");
    }

    /// Revoke the trust of the build root `root`.
    pub(crate) fn revoke(&self, root: &Path) {
        vlie_sync_dispatch::revoke_workspace_in(root, Some(self.config_dir()))
            .expect("the grant is removed from the test's trust list");
    }

    /// The options a sync of the workspace root runs with.
    pub(crate) fn options(&self) -> SyncOptions {
        self.options_for(&self.root)
    }

    /// The options a sync of the build root `root` runs with.
    pub(crate) fn options_for(&self, root: &Path) -> SyncOptions {
        SyncOptions::new(root.to_path_buf())
            .with_trust_config_dir(self.config_dir().to_path_buf())
            .with_cache_root(self.config_dir().join("cache"))
    }

    /// Write `content` to the file at `rel` under the root, with its
    /// directories.
    pub(crate) fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        write_file(&path, content);
    }
}

/// Write `body` as an executable shell script at `path`.
pub(crate) fn write_script(path: &Path, body: &str) {
    create_parent(path);
    vlie_test_support::write_executable(path, format!("#!/bin/sh\n{body}"))
        .expect("the script is written");
}

/// Write `content` to the file at `path`, with its directories.
fn write_file(path: &Path, content: &str) {
    create_parent(path);
    fs::write(path, content).expect("the file is written");
}

fn create_parent(path: &Path) {
    let dir = path.parent().expect("a file path has a directory");
    fs::create_dir_all(dir).expect("the file's directory is created");
}

/// A stand-in `gradlew` at `dir` whose model run appends a line to `runs`,
/// runs the shell lines `before_model`, and writes `model` as the build's
/// raw model. Every other run does nothing.
pub(crate) fn gradle_wrapper(dir: &Path, runs: &Path, before_model: &str, model: &str) {
    write_script(
        &dir.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             {before_model}\n\
             mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n",
            runs.display()
        ),
    );
}

/// The shell lines that say a run started, by creating `started`, and then
/// hold it open until `release` exists, for at most thirty seconds.
pub(crate) fn pause(started: &Path, release: &Path) -> String {
    format!(
        "touch '{}'\n\
         i=0\n\
         while [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done",
        started.display(),
        release.display()
    )
}

/// A stand-in `mvnw` at `dir` for a reactor whose modules are `modules`.
/// Each run appends a line to `runs` and then runs the shell lines `first`.
/// A model run describes the reactor and writes empty dependency lists.
pub(crate) fn maven_wrapper(dir: &Path, runs: &Path, first: &str, modules: &[&str]) {
    let lists: String = modules
        .iter()
        .map(|module| {
            format!("mkdir -p '{module}/.vlie'; echo none > '{module}/.vlie/dependencies.txt'; ")
        })
        .collect();
    let projects: String = modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let module = if *module == "." { "" } else { module };
            let dir = format!("$PWD/{module}");
            format!(
                "<project><groupId>fixture</groupId><artifactId>module-{index}</artifactId>\
                 <version>1</version><build><directory>{dir}/target</directory>\
                 <sourceDirectory>{dir}/src/main/java</sourceDirectory>\
                 </build></project>\n"
            )
        })
        .collect();
    write_script(
        &dir.join("mvnw"),
        &format!(
            "echo x >> '{}'\n\
             {first}\n\
             case \"$*\" in *dependency:list*) {lists};; esac\n\
             case \"$1\" in help:effective-pom)\n\
               for arg in \"$@\"; do case \"$arg\" in -Doutput=*) out=\"${{arg#-Doutput=}}\";; esac; done\n\
               cat > \"$out\" <<EOF\n<projects>\n{projects}</projects>\nEOF\n               ;;\n\
             esac\n\
             exit 0\n",
            runs.display()
        ),
    );
}

/// The number of lines in the file at `path`, none when it doesn't exist.
pub(crate) fn line_count(path: &Path) -> usize {
    fs::read_to_string(path).map_or(0, |text| text.lines().count())
}

/// Block until `path` exists, for at most ten seconds.
pub(crate) fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Run `call` on a thread of its own and return its handle with a receiver
/// that hears when it returned, so a test can tell a call that waits from
/// one that answered.
pub(crate) fn spawn_reporting<T: Send + 'static>(
    call: impl FnOnce() -> T + Send + 'static,
) -> (std::thread::JoinHandle<T>, std::sync::mpsc::Receiver<()>) {
    let (returned, hears) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let result = call();
        let _ = returned.send(());
        result
    });
    (handle, hears)
}

/// Wait for a build's actual lock queue to contain `requests` requests,
/// checking that the latest request hasn't returned while the lock is held.
pub(crate) fn still_waiting(
    root: &Path,
    requests: usize,
    hears: &std::sync::mpsc::Receiver<()>,
) -> bool {
    let lock = vlie_sync_core::run::LockFile::open(root).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if !matches!(hears.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            return false;
        }
        if lock.queued_requests() >= requests {
            return true;
        }
        assert!(
            Instant::now() < deadline,
            "sync did not queue at {}",
            root.display()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
