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
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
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

impl CaptureKit {
    /// Runs `build`, answering its compile tasks' requests until it ends.
    pub(in crate::sync) fn answering<T>(
        &self,
        options: &SyncOptions,
        build: impl FnOnce() -> T,
    ) -> T {
        // Nothing is ever sent: the build's end drops the sender, also when
        // it unwinds, which wakes the thread at once.
        let (running, ended) = sync_channel::<()>(0);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut answers = FxHashMap::default();
                while ended.recv_timeout(POLL_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                    self.answer_requests(options, &mut answers);
                }
            });
            let _running = running;
            build()
        })
    }

    /// Answers each request in the capture directory. `answers` keeps the
    /// answer for each home, so a JDK that gives no plugin is tried and
    /// reported once.
    fn answer_requests(&self, options: &SyncOptions, answers: &mut FxHashMap<String, Answer>) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let requests = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|x| x == "request"));
        for request in requests {
            let answered = std::fs::read_to_string(&request).and_then(|home| {
                let answer = answers
                    .entry(home)
                    .or_insert_with_key(|home| self.answer(Path::new(home), options));
                let part = request.with_extension("part");
                std::fs::write(&part, serde_json::to_vec(answer)?)?;
                std::fs::rename(&part, request.with_extension("answer"))?;
                std::fs::remove_file(&request)
            });
            if let Err(error) = answered {
                // The task stops waiting at its deadline and says so.
                tracing::warn!(%error, request = %request.display(), "a capture request went unanswered");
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
}
