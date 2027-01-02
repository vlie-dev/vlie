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

use std::io::{self, Read};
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

/// Operations used to exchange plugin requests with a running build.
pub trait CaptureExchangeSource {
    /// List pending `.request` entries in the capture directory.
    fn requests(&self, directory: &Path) -> Vec<PathBuf>;
    /// Read a regular request file as UTF-8.
    ///
    /// # Errors
    /// Returns an I/O error if reading the request as UTF-8 fails.
    fn read_request(&self, request: &Path) -> io::Result<String>;
    /// Obtain the kit for the requested JDK.
    ///
    /// # Errors
    /// Returns a kit error if capture cannot be prepared on that JDK.
    fn kit_for(
        &self,
        capture: &CaptureKit,
        home: &Path,
        options: &SyncOptions,
    ) -> Result<CaptureKit, KitError>;
    /// Publish an answer and remove its request.
    ///
    /// # Errors
    /// Returns an I/O error when publishing or removing the request fails.
    fn reply(&self, request: &Path, answer: &Answer) -> io::Result<()>;
    /// Signal that an answer could not be published.
    ///
    /// # Errors
    /// Returns an I/O error when signaling the waiter fails.
    fn signal_unanswered(&self, request: &Path) -> io::Result<()>;
    /// Record why capture is unavailable.
    fn record_off(&self, capture: &CaptureKit, reason: &str);
}

/// The capture exchange over the local filesystem and actual JDK kits.
pub struct DiskCaptureExchange;

impl CaptureExchangeSource for DiskCaptureExchange {
    fn requests(&self, directory: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "request"))
            .collect()
    }

    fn read_request(&self, request: &Path) -> io::Result<String> {
        let mut home = String::new();
        vlie_runtime::filesystem::open_read_no_follow(request)?.read_to_string(&mut home)?;
        Ok(home)
    }

    fn kit_for(
        &self,
        capture: &CaptureKit,
        home: &Path,
        options: &SyncOptions,
    ) -> Result<CaptureKit, KitError> {
        let home = jdk::versioned_jdk_home(home).unwrap_or_else(|| home.to_path_buf());
        capture.for_jdk(&home, options)
    }

    fn reply(&self, request: &Path, answer: &Answer) -> io::Result<()> {
        // A build can leave an arbitrary .part entry. A fresh atomic file
        // must never follow that entry and truncate its target.
        vlie_runtime::fs::write_atomic(&request.with_extension("answer"), |file| {
            serde_json::to_writer(file, answer).map_err(io::Error::from)
        })?;
        std::fs::remove_file(request)
    }

    fn signal_unanswered(&self, request: &Path) -> io::Result<()> {
        if !std::fs::symlink_metadata(request)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "capture request is not a regular file",
            ));
        }
        std::fs::rename(request, request.with_extension("answer"))
    }

    fn record_off(&self, capture: &CaptureKit, reason: &str) {
        capture.record_off(reason);
    }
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
        self.answer_requests_from(&DiskCaptureExchange, options, answers);
    }

    /// Answer requests from a supplied filesystem and kit provider.
    pub fn answer_requests_from(
        &self,
        source: &dyn CaptureExchangeSource,
        options: &SyncOptions,
        answers: &mut FxHashMap<String, Answer>,
    ) {
        let requests = source.requests(&self.dir);
        for request in requests {
            if options.check_cancelled().is_err() {
                return;
            }
            let answered = source.read_request(&request).and_then(|home| {
                let answer = answers
                    .entry(home)
                    .or_insert_with_key(|home| self.answer(source, Path::new(home), options));
                source.reply(&request, answer)
            });
            if let Err(error) = answered {
                // The task must not wait for an answer that never comes, nor
                // this loop meet the request again.
                source.record_off(
                    self,
                    &format!("a compile's request for the capture plugin wasn't answered: {error}"),
                );
                if let Err(error) = source
                    .reply(&request, &Answer::default())
                    .or_else(|_| source.signal_unanswered(&request))
                {
                    let request = request.display();
                    tracing::warn!(%error, %request, "a capture request is left");
                }
            }
        }
    }

    /// What a task that compiles with the JDK at `home` runs with. A Java 8
    /// JVM names the `jre` inside its JDK.
    fn answer(
        &self,
        source: &dyn CaptureExchangeSource,
        home: &Path,
        options: &SyncOptions,
    ) -> Answer {
        match source.kit_for(self, home, options) {
            Ok(kit) => Answer {
                jvm_args: kit.jvm_args(),
                home: Some(kit.home),
            },
            Err(error) => {
                if !matches!(error, KitError::Cancelled) {
                    source.record_off(
                        self,
                        &format!("{error}, so what Gradle compiles with it isn't captured"),
                    );
                }
                Answer::default()
            }
        }
    }
}
