// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The kits a running Gradle build asks for.
//!
//! Only Gradle knows the JDK a compile task runs on: a toolchain, which it
//! may download during the run, a fork's own home, or the daemon's JVM. A
//! task that is about to compile therefore writes that home as
//! `<name>.request` into the capture directory, and the sync, while the build
//! runs, answers in `<name>.answer` with the class directory of that JDK's
//! plugin and the options of the JVM that runs javac with it, or with neither
//! when the JDK gives no plugin. Both sides rename a finished file into
//! place, so neither reads half of one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use rustc_hash::FxHashMap;
use serde::Serialize;

use super::kit::{CaptureKit, KitError};
use crate::jdk;
use crate::options::SyncOptions;

/// How often the capture directory is looked through for requests. A build
/// asks once for each JDK it compiles with, so a wait of this length is met
/// a few times in a build of minutes.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// What a compile task runs with, as the init script reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Answer {
    /// The plugin's class directory; none leaves the compile as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    home: Option<PathBuf>,
    /// The options of the JVM that runs javac.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    jvm_args: Vec<String>,
}

/// The build whose requests are answered. Its end, also by a panic, sets the
/// flag that stops a plugin build and wakes the answering thread.
struct Running {
    ended: Arc<AtomicBool>,
    /// Nothing is ever sent: dropping it wakes the receiver at once.
    _wake: SyncSender<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
    }
}

impl CaptureKit {
    /// Runs `build`, answering its compile tasks' requests until it ends.
    pub fn answering<T>(&self, options: &SyncOptions, build: impl FnOnce() -> T) -> T {
        let ended = Arc::new(AtomicBool::new(false));
        let options = options.clone().cancellable(Arc::clone(&ended));
        let (wake, woken) = sync_channel::<()>(0);
        let running = Running { ended, _wake: wake };
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut answers = FxHashMap::default();
                while woken.recv_timeout(POLL_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                    self.answer_requests(&options, &mut answers);
                }
            });
            let _running = running;
            build()
        })
    }

    /// Answers each request in the capture directory until `options` stops
    /// it. `answers` keeps the answer for each home, so a JDK that gives no
    /// plugin is tried and reported once.
    pub fn answer_requests(&self, options: &SyncOptions, answers: &mut FxHashMap<String, Answer>) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let requests = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|x| x == "request"));
        for request in requests {
            if options.check_cancelled().is_err() {
                return;
            }
            let answered = std::fs::read_to_string(&request).and_then(|home| {
                let answer = answers
                    .entry(home)
                    .or_insert_with_key(|home| self.answer(Path::new(home), options));
                reply(&request, answer)
            });
            if let Err(error) = answered {
                // The task must not wait for an answer that never comes, nor
                // this loop meet the request again.
                self.record_off(&format!(
                    "a compile's request for the capture plugin wasn't answered: {error}"
                ));
                if let Err(error) = reply(&request, &Answer::default())
                    .or_else(|_| std::fs::rename(&request, request.with_extension("answer")))
                {
                    let request = request.display();
                    tracing::warn!(%error, %request, "a capture request is left");
                }
            }
        }
    }

    /// What a task that compiles with the JDK at `home` runs with. A Java 8
    /// JVM names the `jre` inside its JDK.
    fn answer(&self, home: &Path, options: &SyncOptions) -> Answer {
        let home = jdk::versioned_jdk_home(home).unwrap_or_else(|| home.to_path_buf());
        match self.for_jdk(&home, options) {
            Ok(kit) => Answer {
                jvm_args: kit.jvm_args(),
                home: Some(kit.home),
            },
            Err(error) => {
                if !matches!(error, KitError::Cancelled) {
                    self.record_off(&format!(
                        "{error}, so what Gradle compiles with it isn't captured"
                    ));
                }
                Answer::default()
            }
        }
    }
}

/// Puts `answer` beside `request`, whole, and takes the request away.
fn reply(request: &Path, answer: &Answer) -> std::io::Result<()> {
    let part = request.with_extension("part");
    std::fs::write(&part, serde_json::to_vec(answer)?)?;
    std::fs::rename(&part, request.with_extension("answer"))?;
    std::fs::remove_file(request)
}

