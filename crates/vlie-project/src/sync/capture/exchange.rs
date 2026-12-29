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
use crate::sync::jdk;
use crate::sync::options::SyncOptions;

/// How often the capture directory is looked through for requests. A build
/// asks once for each JDK it compiles with, so a wait of this length is met
/// a few times in a build of minutes.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// What a compile task runs with, as the init script reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct Answer {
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
    pub(in crate::sync) fn answering<T>(
        &self,
        options: &SyncOptions,
        build: impl FnOnce() -> T,
    ) -> T {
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
    fn answer_requests(&self, options: &SyncOptions, answers: &mut FxHashMap<String, Answer>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks for the kit of `home` as the init script does.
    fn ask(kit: &CaptureKit, name: &str, home: &Path) -> serde_json::Value {
        let request = kit.dir.join(format!("{name}.request"));
        let part = kit.dir.join(format!("{name}.part"));
        std::fs::write(&part, home.display().to_string()).unwrap();
        std::fs::rename(&part, &request).unwrap();
        let answer = kit.dir.join(format!("{name}.answer"));
        while !answer.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        serde_json::from_slice(&std::fs::read(answer).unwrap()).unwrap()
    }

    fn jdk(home: &Path, version: &str) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/javac"), "").unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
    }

    /// A task on the sync's JDK gets the sync's kit; one on a JDK that gives
    /// no plugin gets none, and the reason is recorded once for all of them.
    #[test]
    fn a_running_build_gets_the_kit_of_each_jdk_it_names() {
        let tmp = tempfile::tempdir().unwrap();
        let (own, old) = (tmp.path().join("own"), tmp.path().join("old"));
        jdk(&own, "25");
        jdk(&old, "1.8.0_402");
        let kit = CaptureKit {
            home: tmp.path().join("classes"),
            wrapper: PathBuf::new(),
            dir: tmp.path().join("capture"),
            jdk: own.clone(),
        };
        kit.open().unwrap();
        let options = SyncOptions::new(PathBuf::new());

        let (same, first, second) = kit.answering(&options, || {
            (
                ask(&kit, "a", &own),
                ask(&kit, "b", &old.join("jre")),
                ask(&kit, "c", &old.join("jre")),
            )
        });

        assert_eq!(same["home"], kit.home.display().to_string());
        let args = same["jvm_args"].as_array().unwrap();
        assert!(args.iter().all(|a| a.as_str().unwrap().starts_with('-')));
        assert!(args.contains(&format!("-Dvlie.capture.dir={}", kit.dir.display()).into()));
        assert_eq!(first, serde_json::json!({}));
        assert_eq!(second, serde_json::json!({}));
        let reasons: Vec<String> = std::fs::read_dir(&kit.dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|x| x == "jsonl"))
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect();
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("is version 8"), "{reasons:?}");
    }

    /// The end of the build ends the answering, also by a panic, so neither
    /// leaves a sync waiting.
    #[test]
    fn answering_ends_with_the_build() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().to_path_buf(),
            jdk: PathBuf::new(),
        };
        let options = SyncOptions::new(PathBuf::new());
        assert_eq!(kit.answering(&options, || 7), 7);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Nothing the closure captures is read after the unwind.
            kit.answering(&options, || panic!("the build broke"))
        }));
        assert!(ended.is_err());
    }
    /// A kit whose capture directory is `dir` and whose own JDK none names.
    fn kit_in(dir: PathBuf) -> CaptureKit {
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir,
            jdk: PathBuf::new(),
        };
        kit.open().unwrap();
        kit
    }

    /// A build that ends, by itself or at its deadline, while a plugin for it
    /// is built doesn't wait for that plugin.
    #[cfg(unix)]
    #[test]
    fn the_end_of_the_build_stops_a_plugin_build() {
        let tmp = tempfile::tempdir().unwrap();
        let slow = tmp.path().join("slow");
        jdk(&slow, "25");
        let started = tmp.path().join("started");
        vlie_test_support::write_executable(
            slow.join("bin/javac"),
            format!("#!/bin/sh\ntouch '{}'\nexec sleep 100\n", started.display()),
        )
        .unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let options = SyncOptions::new(PathBuf::new());

        let began = std::time::Instant::now();
        kit.answering(&options, || {
            std::fs::write(kit.dir.join("a.request"), slow.display().to_string()).unwrap();
            while !started.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert!(began.elapsed() < Duration::from_secs(60), "{began:?}");
        // The build's end is no reason a compile ran uncaptured.
        assert!(
            kit.held()
                .iter()
                .all(|n| !n.to_string_lossy().ends_with("jsonl"))
        );
    }

    /// A request that can't be read is answered with no plugin, and once.
    #[test]
    fn an_unreadable_request_is_answered_without_a_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let request = kit.dir.join("a.request");
        std::fs::write(&request, [0xff, 0xfe]).unwrap();
        let (options, mut answers) = (SyncOptions::new(PathBuf::new()), FxHashMap::default());
        kit.answer_requests(&options, &mut answers);
        kit.answer_requests(&options, &mut answers);
        assert!(!request.exists());
        assert_eq!(std::fs::read(kit.dir.join("a.answer")).unwrap(), b"{}");
        let reasons = kit.held();
        assert_eq!(reasons.len(), 2, "{reasons:?}");
    }
}
