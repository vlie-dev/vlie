// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The resource sampler: the resident memory and processor time of a
//! server's whole process tree, read every 100 ms (REQ-3967, REQ-3968,
//! REQ-3969).
//!
//! A server that imports a build runs Maven or Gradle in child processes,
//! so the tree is walked from the server's own process on every sample,
//! and a child that exits takes its memory out of the next sample.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};

/// How often the sampler reads the process tree.
const INTERVAL: Duration = Duration::from_millis(100);

/// One reading of the process tree.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Sample {
    pub at: Instant,
    /// Resident memory of every process in the tree, in bytes.
    pub resident: u64,
    /// User and system processor time the tree has used, in milliseconds,
    /// counting only processes alive at this reading.
    pub cpu_ms: u64,
}

/// A running sampler of one process tree.
pub(crate) struct Sampler {
    samples: Arc<Mutex<Vec<Sample>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Sampler {
    /// Start sampling the tree under `root`.
    pub(crate) fn start(root: u32) -> Self {
        let samples = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let samples = Arc::clone(&samples);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let Ok(mut system) = System::new_with_specifics(RefreshKind::nothing()) else {
                    return;
                };
                while !stop.load(Ordering::Relaxed) {
                    if let Some(sample) = read(&mut system, Pid::from_u32(root)) {
                        samples.lock().push(sample);
                    }
                    std::thread::sleep(INTERVAL);
                }
            })
        };
        Self {
            samples,
            stop,
            thread: Some(thread),
        }
    }

    /// Every sample taken so far.
    pub(crate) fn samples(&self) -> Vec<Sample> {
        self.samples.lock().clone()
    }

    /// Stop sampling and return every sample.
    pub(crate) fn stop(mut self) -> Vec<Sample> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.samples()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Read the tree under `root` once, or `None` when `root` is gone.
fn read(system: &mut System, root: Pid) -> Option<Sample> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory().with_cpu(),
    );
    let processes = system.processes();
    processes.get(&root)?;
    let mut children: BTreeMap<Pid, Vec<Pid>> = BTreeMap::new();
    for (pid, process) in processes {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let mut tree = BTreeSet::new();
    let mut queue = vec![root];
    while let Some(pid) = queue.pop() {
        if tree.insert(pid) {
            queue.extend(children.get(&pid).into_iter().flatten().copied());
        }
    }
    let (resident, cpu_ms) = tree
        .iter()
        .filter_map(|pid| processes.get(pid))
        .fold((0, 0), |(memory, cpu), p| {
            (memory + p.memory(), cpu + p.accumulated_cpu_time())
        });
    Some(Sample {
        at: Instant::now(),
        resident,
        cpu_ms,
    })
}

/// The highest resident memory among `samples`.
pub(crate) fn peak(samples: &[Sample]) -> Option<u64> {
    samples.iter().map(|s| s.resident).max()
}

/// The resident memory of the last sample at or before `at`.
pub(crate) fn resident_at(samples: &[Sample], at: Instant) -> Option<u64> {
    samples
        .iter()
        .take_while(|s| s.at <= at)
        .last()
        .map(|s| s.resident)
}

/// The resident memory of the first sample at or after `at`: a milestone
/// within 100 ms of spawn has no sample after it that came earlier than the
/// process had loaded, so the reading before it would be of a process that
/// has barely started.
pub(crate) fn resident_after(samples: &[Sample], at: Instant) -> Option<u64> {
    samples.iter().find(|s| s.at >= at).map(|s| s.resident)
}

/// The processor time the tree used between `from` and `to`, in seconds,
/// from the samples nearest each end.
pub(crate) fn cpu_between(samples: &[Sample], from: Instant, to: Instant) -> Option<f64> {
    let start = samples.iter().take_while(|s| s.at <= from).last()?;
    let end = samples.iter().take_while(|s| s.at <= to).last()?;
    Some(end.cpu_ms.saturating_sub(start.cpu_ms) as f64 / 1000.0)
}

/// The resident memory once it settles after `from`: the first value that
/// stays within 2% for 5 s, or the last value 60 s after `from`
/// (REQ-3968).
pub(crate) fn settled_after(samples: &[Sample], from: Instant) -> Option<u64> {
    stable_after(samples, from).or_else(|| {
        samples
            .iter()
            .rfind(|s| s.at >= from && s.at <= from + SETTLE_LIMIT)
            .map(|s| s.resident)
    })
}

/// How long memory may take to settle before its last value is taken.
pub(crate) const SETTLE_LIMIT: Duration = Duration::from_secs(60);

/// The first resident value after `from` that stays within 2% for 5 s,
/// within [`SETTLE_LIMIT`], or `None` when none has yet.
pub(crate) fn stable_after(samples: &[Sample], from: Instant) -> Option<u64> {
    const WINDOW: Duration = Duration::from_secs(5);
    let after: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.at >= from && s.at <= from + SETTLE_LIMIT)
        .collect();
    for (i, start) in after.iter().enumerate() {
        let window: Vec<&&Sample> = after[i..]
            .iter()
            .take_while(|s| s.at <= start.at + WINDOW)
            .collect();
        let spans_window = window.last().is_some_and(|s| s.at >= start.at + WINDOW);
        let stable = window.iter().all(|s| {
            let (lo, hi) = (
                s.resident.min(start.resident),
                s.resident.max(start.resident),
            );
            lo > 0 && (hi - lo) as f64 / lo as f64 <= 0.02
        });
        if spans_window && stable {
            return Some(start.resident);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(start: Instant, values: &[(u64, u64)]) -> Vec<Sample> {
        values
            .iter()
            .enumerate()
            .map(|(i, &(resident, cpu_ms))| Sample {
                at: start + INTERVAL * i as u32,
                resident,
                cpu_ms,
            })
            .collect()
    }

    #[test]
    fn the_sampler_reads_its_own_process_tree() {
        let sampler = Sampler::start(std::process::id());
        // A loaded machine can delay the sampler by any amount, so wait for
        // the readings themselves; the test runner's time limit bounds this.
        while sampler.samples().len() < 2 {
            let running = sampler.thread.as_ref().is_some_and(|t| !t.is_finished());
            assert!(running, "the sampler thread ended early");
            std::thread::sleep(Duration::from_millis(10));
        }
        let samples = sampler.stop();
        assert!(samples.len() >= 2, "{} samples", samples.len());
        assert!(samples.iter().all(|s| s.resident > 0));
    }

    #[test]
    fn a_child_process_counts_in_the_tree() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let mut system = System::new_with_specifics(RefreshKind::nothing()).unwrap();
        let alone = read(&mut system, Pid::from_u32(child.id()))
            .unwrap()
            .resident;
        let tree = read(&mut system, Pid::from_u32(std::process::id()))
            .unwrap()
            .resident;
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(alone > 0);
        assert!(tree > alone);
    }

    #[test]
    fn cpu_between_two_instants_is_the_difference_of_their_samples() {
        let start = Instant::now();
        let samples = series(start, &[(1, 100), (1, 250), (1, 900)]);
        let used = cpu_between(&samples, start, start + INTERVAL * 2).unwrap();
        assert!((used - 0.8).abs() < 1e-9);
    }

    #[test]
    fn memory_settles_at_the_first_value_stable_for_five_seconds() {
        let start = Instant::now();
        let mut values: Vec<(u64, u64)> = vec![(500, 0); 10];
        values.extend(std::iter::repeat_n((200, 0), 60));
        let samples = series(start, &values);
        assert_eq!(settled_after(&samples, start), Some(200));
        assert_eq!(peak(&samples), Some(500));
        assert_eq!(resident_at(&samples, start + INTERVAL * 3), Some(500));
    }

    #[test]
    fn resident_memory_after_an_instant_is_the_first_sample_from_it() {
        let start = Instant::now();
        let samples = series(start, &[(10, 0), (700, 0), (900, 0)]);
        assert_eq!(resident_after(&samples, start), Some(10));
        assert_eq!(resident_after(&samples, start + INTERVAL / 2), Some(700));
        assert_eq!(resident_after(&samples, start + INTERVAL * 3), None);
    }

    #[test]
    fn memory_that_never_settles_reports_its_last_value() {
        let start = Instant::now();
        let values: Vec<(u64, u64)> = (0..70).map(|i| (100 + i * 10, 0)).collect();
        assert_eq!(settled_after(&series(start, &values), start), Some(790));
    }
}
