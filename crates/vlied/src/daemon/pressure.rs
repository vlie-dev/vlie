// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The operating system's memory pressure warning, on which an idle daemon
//! exits (`REQ-0765`). Windows has no source.

use tokio::sync::watch;

/// Names the Linux pressure file in place of `/proc/pressure/memory`.
#[cfg(target_os = "linux")]
const PRESSURE_FILE_VAR: &str = "VLIE_DAEMON_PRESSURE_FILE";

/// Set `pressed` once the system warns of memory pressure. Call it on the
/// daemon's runtime.
#[cfg(target_os = "linux")]
pub(super) fn watch(pressed: watch::Sender<bool>) {
    let path = std::env::var_os(PRESSURE_FILE_VAR)
        .map_or_else(|| "/proc/pressure/memory".into(), std::path::PathBuf::from);
    tokio::spawn(linux::watch(path, pressed));
}

/// Set `pressed` once the system warns of memory pressure.
#[cfg(target_os = "macos")]
pub(super) fn watch(pressed: watch::Sender<bool>) {
    macos::watch(pressed);
}

/// Set `pressed` once the system warns of memory pressure.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn watch(_pressed: watch::Sender<bool>) {}

/// Linux reports pressure as the time tasks have stalled for memory (PSI).
/// The stall total is sampled, because a PSI trigger needs a privilege on
/// older kernels.
#[cfg(target_os = "linux")]
mod linux {
    use std::fs::OpenOptions;
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use tokio::sync::watch;
    use tokio::time::Instant;

    /// How often the stall total is read.
    const SAMPLE: Duration = Duration::from_secs(2);
    /// The share of a sample, one in this many, that stalled tasks make a
    /// warning.
    const WARNING_SHARE: u128 = 10;
    /// A PSI sample contains two short lines. Limit overridden input too.
    const MAX_SAMPLE_BYTES: usize = 4096;

    pub(super) async fn watch(path: PathBuf, pressed: watch::Sender<bool>) {
        let mut samples = tokio::time::interval(SAMPLE);
        samples.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last: Option<(u64, Instant)> = None;
        loop {
            samples.tick().await;
            // The kernel formats the normal file in memory. An override may
            // be absent, malformed or too large.
            let Some(total) = read_stall_total(&path) else {
                continue;
            };
            let now = Instant::now();
            if let Some((before, then)) = last
                && warns(total.saturating_sub(before), now.duration_since(then))
            {
                pressed.send_replace(true);
                return;
            }
            last = Some((total, now));
        }
    }

    fn read_stall_total(path: &Path) -> Option<u64> {
        // A mistaken FIFO override must not block a transport thread at open.
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut text = String::new();
        file.take(MAX_SAMPLE_BYTES as u64 + 1)
            .read_to_string(&mut text)
            .ok()?;
        if text.len() > MAX_SAMPLE_BYTES {
            return None;
        }
        stall_total(&text)
    }

    /// The microseconds some task has stalled for memory since boot.
    fn stall_total(text: &str) -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix("some "))?
            .split_whitespace()
            .find_map(|field| field.strip_prefix("total="))?
            .parse()
            .ok()
    }

    /// Whether `stalled` microseconds over `elapsed` are a warning.
    fn warns(stalled: u64, elapsed: Duration) -> bool {
        stalled > 0 && u128::from(stalled) * WARNING_SHARE >= elapsed.as_micros()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn stall_totals_handle_boundaries_and_malformed_samples() {
            for total in [0, 1, 200_000, u64::MAX] {
                let sample = format!("some avg10=0.00 total={total}\nfull total=1\n");
                assert_eq!(stall_total(&sample), Some(total));
            }
            for sample in [
                "",
                "some avg10=0.00",
                "some total=",
                "some total=-1",
                "some total=18446744073709551616",
            ] {
                assert_eq!(stall_total(sample), None, "{sample:?}");
            }
            assert!(warns(u64::MAX, Duration::from_secs(2)));
            assert!(!warns(0, Duration::ZERO));
        }

        #[test]
        fn pressure_file_samples_are_bounded_and_complete() {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("pressure");
            assert_eq!(read_stall_total(&path), None);
            let sample = "some avg10=0.00 total=1234\nfull total=1\n";
            std::fs::write(&path, sample).unwrap();
            assert_eq!(read_stall_total(&path), Some(1234));
            for size in [4096, 4097] {
                std::fs::write(
                    &path,
                    format!("{sample}{}", " ".repeat(size - sample.len())),
                )
                .unwrap();
                assert_eq!(read_stall_total(&path), (size == 4096).then_some(1234));
            }
            std::fs::write(&path, b"some total=1234\n\xff").unwrap();
            assert_eq!(read_stall_total(&path), None);
            assert_eq!(read_stall_total(directory.path()), None);
            let fifo = directory.path().join("fifo");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            assert_eq!(read_stall_total(&fifo), None);
        }

        #[test]
        fn a_tenth_of_the_time_stalled_is_a_warning() {
            let text = "some avg10=0.00 avg60=0.00 avg300=0.00 total=1234\n\
                        full avg10=0.00 avg60=0.00 avg300=0.00 total=99\n";
            assert_eq!(stall_total(text), Some(1234));
            assert_eq!(stall_total("full total=1\n"), None);
            assert!(!warns(0, SAMPLE));
            assert!(!warns(199_999, SAMPLE));
            assert!(warns(200_000, SAMPLE));
        }
    }
}

/// macOS sends pressure warnings to a dispatch source.
#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    use tokio::sync::watch;

    /// `DISPATCH_MEMORYPRESSURE_WARN` and `_CRITICAL`.
    const WARN_OR_CRITICAL: usize = 0x02 | 0x04;

    /// The opaque type of a dispatch source's kind.
    #[repr(C)]
    struct SourceType {
        _private: [u8; 0],
    }

    unsafe extern "C" {
        static _dispatch_source_type_memorypressure: SourceType;
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
        fn dispatch_source_create(
            kind: *const SourceType,
            handle: usize,
            mask: usize,
            queue: *mut c_void,
        ) -> *mut c_void;
        fn dispatch_set_context(object: *mut c_void, context: *mut c_void);
        fn dispatch_source_set_event_handler_f(
            source: *mut c_void,
            handler: extern "C" fn(*mut c_void),
        );
        fn dispatch_resume(object: *mut c_void);
    }

    extern "C" fn warned(context: *mut c_void) {
        // SAFETY: the context is the sender `watch` leaked for this source,
        // which is never freed.
        let pressed = unsafe { &*context.cast::<watch::Sender<bool>>() };
        pressed.send_replace(true);
    }

    pub(super) fn watch(pressed: watch::Sender<bool>) {
        // SAFETY: the calls create a source of the memory pressure kind on a
        // global queue, which needs no handle. The context outlives the
        // source, because both live as long as the process, and both are set
        // before the source is resumed.
        unsafe {
            let source = dispatch_source_create(
                &raw const _dispatch_source_type_memorypressure,
                0,
                WARN_OR_CRITICAL,
                dispatch_get_global_queue(0, 0),
            );
            if source.is_null() {
                tracing::warn!(
                    target: vlie_lsp::logging::DAEMON_TARGET,
                    "memory pressure can't be watched"
                );
                return;
            }
            dispatch_set_context(source, Box::into_raw(Box::new(pressed)).cast());
            dispatch_source_set_event_handler_f(source, warned);
            dispatch_resume(source);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_pressure_event_sets_the_warning() {
            let (pressed, warning) = watch::channel(false);
            // The real source is created too, and the system stays silent.
            super::watch(pressed.clone());
            let context = Box::into_raw(Box::new(pressed));
            warned(context.cast());
            assert!(*warning.borrow());
            // SAFETY: the box was leaked just above, and only the call to
            // `warned`, which has returned, read it.
            drop(unsafe { Box::from_raw(context) });
        }
    }
}

#[cfg(all(test, not(any(target_os = "linux", target_os = "macos"))))]
mod tests {
    use super::*;

    /// The budget is all such a system gets: nothing warns it.
    #[test]
    fn no_pressure_is_watched() {
        let (pressed, warning) = watch::channel(false);
        watch(pressed);
        assert!(!*warning.borrow());
    }
}
