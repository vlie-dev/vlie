// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the daemon's own process is, and so which calls it can answer itself:
//! those that would run the same in a process of their own (`REQ-0768`).

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use vlied::WorkspaceSession;

use vlie::daemon::Call;

/// The variables a session takes a path from as it stands, so a relative one
/// means a place under the client's working directory. `PATH` holds several.
/// The others that name directories count as unset when they are relative.
const PATH_VARIABLES: &[&str] = &[
    "GRADLE_USER_HOME",
    "HOME",
    "JAVA_HOME",
    "KOTLIN_HOME",
    "KOTLIN_STDLIB",
    "PATH",
    "TEMP",
    "TMP",
    "TMPDIR",
    "USERPROFILE",
    "XDG_CONFIG_HOME",
];

/// The filesystem identity that keys a daemon workspace session.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct CanonicalRoot(PathBuf);

impl CanonicalRoot {
    /// Resolve a root, including symlink aliases, before indexing it.
    pub(super) fn new(path: &Path) -> std::io::Result<Self> {
        path.canonicalize().map(Self)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

/// What the daemon's process was started as.
pub(super) struct DaemonHost {
    workspaces: Mutex<FxHashMap<CanonicalRoot, Arc<WorkspaceSlot>>>,
    launch: Launch,
    /// What the log had to say about the environment's filter. A session here
    /// has the same environment, and its client is to hear of it too.
    log_notice: Option<String>,
}

impl DaemonHost {
    /// Reads this process's own state. Call it before another thread starts,
    /// as [`vlie::daemon::umask`] asks.
    pub(super) fn of_this_process(log_notice: Option<String>) -> Self {
        Self {
            workspaces: Mutex::default(),
            launch: Launch {
                engine: std::env::current_exe()
                    .ok()
                    .and_then(|path| EngineFile::read(&path)),
                environment: std::env::vars_os().collect(),
                umask: vlie::daemon::umask(),
            },
            log_notice,
        }
    }

    /// Whether this process does for `call` what the engine beside its client
    /// would.
    pub(super) fn matches(&self, call: &Call) -> bool {
        self.launch.serves(&Launch {
            engine: EngineFile::read(Path::new(&call.engine)),
            environment: call.environment.iter().cloned().collect(),
            umask: call.umask,
        })
    }

    /// One session per canonical root, with a lock held only for work on that root.
    pub(super) fn workspace(&self, root: CanonicalRoot) -> Arc<WorkspaceSlot> {
        // The map contains only session handles; no workspace code runs under its lock.
        self.workspaces.lock().entry(root).or_default().clone()
    }

    pub(super) fn log_notice(&self) -> Option<&str> {
        self.log_notice.as_deref()
    }
}

/// A serialized workspace, including the recovery boundary for every call.
pub(super) struct WorkspaceSlot(Mutex<WorkspaceSession>);

impl Default for WorkspaceSlot {
    fn default() -> Self {
        Self(Mutex::new(WorkspaceSession::retained()))
    }
}

impl WorkspaceSlot {
    pub(super) fn run<T>(
        &self,
        cancellation: &vlied::CallCancellation,
        work: impl FnOnce(&mut WorkspaceSession) -> T,
    ) -> std::thread::Result<Option<T>> {
        let mut workspace = loop {
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            if let Some(workspace) = self.0.try_lock_for(std::time::Duration::from_millis(10)) {
                break workspace;
            }
        };
        // Any panicked session is replaced before its lock is released, so
        // no caller can observe the partially modified captured state.
        let answer = vlie_common::isolation::catch(AssertUnwindSafe(|| work(&mut workspace)));
        if answer.is_err() {
            *workspace = WorkspaceSession::retained();
        }
        answer.map(Some)
    }
}

/// What a process has from its start that can change an answer. Its working
/// directory is left out: see [`Launch::serves`].
#[derive(Clone, Debug)]
struct Launch {
    engine: Option<EngineFile>,
    environment: BTreeMap<OsString, OsString>,
    umask: Option<u32>,
}

impl Launch {
    /// Whether a session started as `call` runs the same in this process.
    ///
    /// Every variable counts, because an extension's imports can name any. A
    /// client from another copy of the build, or from a rebuild of uncommitted
    /// changes, has another engine under the same build ID. The daemon doesn't
    /// stay in a client's working directory, which a session reaches through
    /// relative paths in the environment alone, so a call that has one needs a
    /// process of its own.
    fn serves(&self, call: &Launch) -> bool {
        call.engine.is_some()
            && call.engine == self.engine
            && call.umask == self.umask
            && call.environment == self.environment
            && !call.has_relative_paths()
    }

    fn has_relative_paths(&self) -> bool {
        PATH_VARIABLES.iter().any(|name| {
            let Some(value) = self.environment.get(OsStr::new(name)) else {
                return false;
            };
            if *name == "PATH" {
                // An empty entry stands for the working directory.
                return std::env::split_paths(value).any(|path| !path.is_absolute());
            }
            !value.is_empty() && !Path::new(value).is_absolute()
        })
    }
}

/// One version of an engine file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EngineFile {
    path: PathBuf,
    length: u64,
    modified: SystemTime,
}

impl EngineFile {
    fn read(path: &Path) -> Option<Self> {
        let path = path.canonicalize().ok()?;
        let metadata = path.metadata().ok()?;
        Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok()?,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panicked_workspace_is_rebuilt_and_others_stay_warm() {
        let host = DaemonHost::of_this_process(None);
        let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        let slots: Vec<_> = dirs
            .iter()
            .map(|dir| {
                std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
                host.workspace(CanonicalRoot::new(dir.path()).unwrap())
            })
            .collect();
        let alias = host.workspace(CanonicalRoot::new(&dirs[0].path().join(".")).unwrap());
        assert!(Arc::ptr_eq(&alias, &slots[0]));
        let check = |slot: &WorkspaceSlot, dir: &Path| {
            slot.run(&vlied::CallCancellation::default(), |workspace| {
                workspace
                    .check(
                        vlied::CheckRequest {
                            project_dir: dir,
                            config_path: None,
                            jobs_flag: Some(1),
                            only: None,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                measure: vlied::Measure::default(),
                                format: vlie::cli::OutputFormat::Text,
                            },
                        },
                        |_| {},
                    )
                    .unwrap()
                    .timings
                    .warm
            })
            .unwrap()
            .unwrap()
        };
        for (slot, dir) in slots.iter().zip(&dirs) {
            assert!(!check(slot, dir.path()));
        }
        std::thread::scope(|scope| {
            let panicked = scope.spawn(|| {
                slots[0].run(&vlied::CallCancellation::default(), |_| {
                    panic!("injected workspace panic")
                })
            });
            let second = scope.spawn(|| check(&slots[1], dirs[1].path()));
            let third = scope.spawn(|| check(&slots[2], dirs[2].path()));
            assert!(panicked.join().unwrap().is_err());
            assert!(second.join().unwrap());
            assert!(third.join().unwrap());
        });
        assert!(!check(&slots[0], dirs[0].path()));
        assert!(check(&slots[0], dirs[0].path()));
    }

    /// REQ-0768: a call whose engine, environment or umask differs isn't
    /// answered by this process, and neither is one whose environment leads to
    /// its working directory.
    #[test]
    fn only_a_call_like_this_process_is_served() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let absolute = |name: &str| format!("{root}{name}");
        let engine = |path: &str, length| {
            Some(EngineFile {
                path: path.into(),
                length,
                modified: SystemTime::UNIX_EPOCH,
            })
        };
        let environment = |set: &[(&str, &str)]| -> BTreeMap<OsString, OsString> {
            let base = [("SHLVL", "1"), ("JAVA_HOME", &*absolute("jdk"))];
            let all = base.iter().chain(set);
            all.map(|(name, value)| (name.into(), value.into()))
                .collect()
        };
        let host = Launch {
            engine: engine("vlied", 1),
            environment: environment(&[]),
            umask: Some(0o022),
        };
        let with = |set: &[(&str, &str)]| Launch {
            environment: environment(set),
            ..host.clone()
        };
        assert!(host.serves(&host), "the same");
        for (case, call) in [
            ("another shell level", with(&[("SHLVL", "2")])),
            ("another JDK", with(&[("JAVA_HOME", &absolute("other"))])),
            ("one variable more", with(&[("EXTENSIONS", "x")])),
            (
                "another umask",
                Launch {
                    umask: Some(0o077),
                    ..host.clone()
                },
            ),
            (
                "another copy of the engine",
                Launch {
                    engine: engine("copy/vlied", 1),
                    ..host.clone()
                },
            ),
            (
                "a rebuilt engine",
                Launch {
                    engine: engine("vlied", 2),
                    ..host.clone()
                },
            ),
            (
                "no engine",
                Launch {
                    engine: None,
                    ..host.clone()
                },
            ),
        ] {
            assert!(!host.serves(&call), "{case}");
        }

        let entries = |last: &str| {
            let paths = [PathBuf::from(absolute("bin")), PathBuf::from(last)];
            std::env::join_paths(paths).unwrap().into_string().unwrap()
        };
        for (name, value, served) in [
            ("JAVA_HOME", "jdk".to_owned(), false),
            ("TMPDIR", "tmp".to_owned(), false),
            ("TMPDIR", String::new(), true),
            ("PATH", entries("tools"), false),
            ("PATH", entries(""), false),
            ("PATH", entries(&absolute("tools")), true),
            ("LANG", "en_US.UTF-8".to_owned(), true),
        ] {
            let same = with(&[(name, &value)]);
            assert_eq!(same.serves(&same), served, "{name}={value:?}");
        }
    }
}
