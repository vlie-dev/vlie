// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The resource sampler: the resident memory and processor time of a
//! server's whole process tree, read every 100 ms (REQ-3967, REQ-3968,
//! REQ-3969).
//!
//! A server that imports a build runs Maven or Gradle in child processes,
//! so the tree is walked from the server's own process on every sample. A
//! process counts once, whatever its threads, and stays in the tree when
//! its parent exits before it. One that exits takes its memory out of the
//! next sample, and the processor time it used stays in the total.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, RefreshKind, System};

use crate::lsp_client::{Tree, refresh};

/// How often the sampler reads the process tree.
const INTERVAL: Duration = Duration::from_millis(100);

/// One reading of the process tree.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Sample {
    pub at: Instant,
    /// The resident memory of each process in the tree, summed, in bytes.
    /// Memory two of them share counts in both.
    pub resident: u64,
    /// User and system processor time the tree has used, in milliseconds,
    /// with that of each process that has exited since as it was last read.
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
                let Some(mut reader) = Reader::new(root) else {
                    return;
                };
                while !stop.load(Ordering::Relaxed) {
                    if let Some(sample) = reader.read() {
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
        self.with_samples(<[Sample]>::to_vec)
    }

    /// What `read` makes of the samples taken so far, without a copy of
    /// them. The sampler waits while it runs.
    pub(crate) fn with_samples<T>(&self, read: impl FnOnce(&[Sample]) -> T) -> T {
        read(&self.samples.lock())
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

/// Reads one process tree, remembering what it saw of it.
struct Reader {
    system: System,
    root: Pid,
    /// The tree, from the first reading on.
    tree: Option<Tree>,
    /// The processor time of every process seen in the tree, by its number
    /// and start time, in milliseconds.
    cpu: BTreeMap<(Pid, u64), u64>,
}

impl Reader {
    /// A reader of the tree under `root`, or `None` on a platform whose
    /// processes can't be read.
    fn new(root: u32) -> Option<Self> {
        Some(Self {
            system: System::new_with_specifics(RefreshKind::nothing()).ok()?,
            root: Pid::from_u32(root),
            tree: None,
            cpu: BTreeMap::new(),
        })
    }

    /// Read the tree once, or return `None` when its root has exited, also
    /// when nobody has waited for it yet.
    fn read(&mut self) -> Option<Sample> {
        let running = refresh(
            &mut self.system,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        let root = self.system.process(self.root)?;
        if matches!(root.status(), ProcessStatus::Zombie | ProcessStatus::Dead) {
            return None;
        }
        let start = root.start_time();
        let tree = self.tree.get_or_insert_with(|| Tree::new(self.root, start));
        // Another process has the root's number now.
        if !tree.members().any(|m| m == (self.root, start)) {
            return None;
        }
        tree.grow(&running);
        let mut resident = 0;
        for (pid, start) in tree.members() {
            if let Some(process) = self.system.process(pid)
                && process.start_time() == start
            {
                resident += process.memory();
                self.cpu
                    .insert((pid, start), process.accumulated_cpu_time());
            }
        }
        Some(Sample {
            at: Instant::now(),
            resident,
            cpu_ms: self.cpu.values().sum(),
        })
    }
}

/// The highest resident memory among `samples`.
pub(crate) fn peak(samples: &[Sample]) -> Option<u64> {
    samples.iter().map(|s| s.resident).max()
}

/// The last sample at or before `at`; the samples are in the order they were
/// taken.
fn last_at(samples: &[Sample], at: Instant) -> Option<&Sample> {
    samples[..samples.partition_point(|s| s.at <= at)].last()
}

/// The resident memory of the last sample at or before `at`.
pub(crate) fn resident_at(samples: &[Sample], at: Instant) -> Option<u64> {
    last_at(samples, at).map(|s| s.resident)
}

/// The resident memory of the first sample at or after `at`: a milestone
/// within 100 ms of spawn has no sample after it that came earlier than the
/// process had loaded, so the reading before it would be of a process that
/// has barely started.
pub(crate) fn resident_after(samples: &[Sample], at: Instant) -> Option<u64> {
    let from = samples.partition_point(|s| s.at < at);
    samples.get(from).map(|s| s.resident)
}

/// The processor time the tree used between `from` and `to`, in seconds,
/// from the samples nearest each end.
pub(crate) fn cpu_between(samples: &[Sample], from: Instant, to: Instant) -> Option<f64> {
    let start = last_at(samples, from)?;
    let end = last_at(samples, to)?;
    Some(end.cpu_ms.saturating_sub(start.cpu_ms) as f64 / 1000.0)
}

/// The resident memory once it settles after `from`: the first value that
/// stays within 2% for 5 s, or the last value 60 s after `from`
/// (REQ-3968).
pub(crate) fn settled_after(samples: &[Sample], from: Instant) -> Option<u64> {
    stable_after(samples, from).or_else(|| settling(samples, from).last().map(|s| s.resident))
}

/// The samples from `from` on, up to [`SETTLE_LIMIT`] after it.
fn settling(samples: &[Sample], from: Instant) -> &[Sample] {
    let start = samples.partition_point(|s| s.at < from);
    let end = samples.partition_point(|s| s.at <= from + SETTLE_LIMIT);
    &samples[start..end]
}

/// How long memory may take to settle before its last value is taken.
pub(crate) const SETTLE_LIMIT: Duration = Duration::from_secs(60);

/// The first resident value after `from` that stays within 2% for 5 s,
/// within [`SETTLE_LIMIT`], or `None` when none has yet.
pub(crate) fn stable_after(samples: &[Sample], from: Instant) -> Option<u64> {
    const WINDOW: Duration = Duration::from_secs(5);
    let after = settling(samples, from);
    let within = |s: &Sample, start: &Sample| {
        let lo = s.resident.min(start.resident);
        let hi = s.resident.max(start.resident);
        lo > 0 && (hi - lo) as f64 / lo as f64 <= 0.02
    };
    let settled = after.iter().enumerate().find(|(i, start)| {
        // No sample is exactly at the window's end, so the first one past
        // it says that the memory held for the whole window.
        let end = start.at + WINDOW;
        let held = after[*i..].iter().take_while(|s| within(s, start));
        held.last().is_some_and(|s| s.at >= end)
    });
    settled.map(|(_, start)| start.resident)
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

    #[cfg(unix)]
    #[test]
    fn a_child_process_counts_in_the_tree() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let resident = |root| Reader::new(root).unwrap().read().unwrap().resident;
        let alone = resident(child.id());
        let tree = resident(std::process::id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(alone > 0);
        assert!(tree > alone);
    }

    /// The kernel lists each thread beside the processes, with the memory
    /// of the whole process, so a reading that takes a thread for a child
    /// counts that memory once per thread. The child is this test again.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_threads_of_a_process_add_nothing_to_its_memory() {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        use std::process::{Command, Stdio};

        const CHILD: &str = "VLIE_BENCH_SAMPLER_THREADS";
        const THREADS: usize = 16;
        if std::env::var_os(CHILD).is_some() {
            for _ in 0..THREADS {
                std::thread::spawn(std::thread::park);
            }
            writeln!(std::io::stdout(), "\nthreads started").unwrap();
            // The parent closes the input when it has its reading.
            let _ = std::io::stdin().read(&mut [0]);
            return;
        }
        let name = std::thread::current().name().unwrap().to_string();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let started = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .any(|line| line == "threads started");
        assert!(started, "the child ended before it started its threads");
        let sampled = Reader::new(child.id()).unwrap().read().unwrap().resident;
        let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).unwrap();
        let field = |name: &str| -> u64 {
            let line = status.lines().find_map(|l| l.strip_prefix(name)).unwrap();
            line.split_whitespace().next().unwrap().parse().unwrap()
        };
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(field("Threads:") > THREADS as u64, "{status}");
        let resident = field("VmRSS:") * 1024;
        assert!(
            sampled < 2 * resident,
            "sampled {sampled} bytes of a process that holds {resident}"
        );
    }

    /// A crashed server that nobody waited for is still listed, with no
    /// memory, which isn't a reading of a server that gave its memory back.
    #[cfg(unix)]
    #[test]
    fn a_root_that_exited_has_no_reading() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let mut reader = Reader::new(child.id()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut reading = reader.read();
        while reading.is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            reading = reader.read();
        }
        child.wait().unwrap();
        assert_eq!(reading, None);
    }

    /// A build tool that has exited used its processor time all the same, so
    /// the total never falls below what was read.
    #[cfg(unix)]
    #[test]
    fn the_time_a_child_used_stays_after_it_exits() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .unwrap();
        let mut reader = Reader::new(std::process::id()).unwrap();
        let used = |reader: &Reader| -> u64 {
            let of_child = |(pid, _): &(Pid, u64)| pid.as_u32() == child.id();
            reader
                .cpu
                .iter()
                .filter(|(k, _)| of_child(k))
                .map(|(_, ms)| *ms)
                .sum()
        };
        while used(&reader) < 200 {
            reader.read().unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        let while_running = reader.read().unwrap().cpu_ms;
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(reader.read().unwrap().cpu_ms >= while_running);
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

    /// A reading takes time of its own, so no sample is exactly five seconds
    /// after another, and memory that doesn't change has settled all the
    /// same.
    #[test]
    fn memory_settles_whatever_the_time_between_two_samples() {
        let start = Instant::now();
        let every = Duration::from_millis(103);
        let samples = |count: u32| -> Vec<Sample> {
            let at = |i| start + every * i;
            let sample = |i| Sample {
                at: at(i),
                resident: 200,
                cpu_ms: 0,
            };
            (0..count).map(sample).collect()
        };
        // The 49th sample after the first is the first one past 5 s.
        assert_eq!(stable_after(&samples(49), start), None);
        assert_eq!(stable_after(&samples(50), start), Some(200));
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
