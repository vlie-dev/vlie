// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use sysinfo::Pid;
use vlie_bench_harness::lsp_client::tree::{Ending, Processes, Running, Tree};
use vlie_bench_harness::sampler::{
    Observed, ProcessTable, Reader, Sample, cpu_between, peak, resident_after, resident_at,
    settled_after, stable_after,
};

fn running(pid: u32, parent: u32, start: u64) -> Running {
    Running {
        pid: Pid::from_u32(pid),
        parent: Some(Pid::from_u32(parent)),
        start,
    }
}

/// A machine that shows one listing per look, the last one from then on.
struct Machine {
    looks: Vec<Vec<Running>>,
    seen: usize,
    sent: Vec<(u32, Ending)>,
}

impl Machine {
    fn new(looks: Vec<Vec<Running>>) -> Self {
        Self {
            looks,
            seen: 0,
            sent: Vec::new(),
        }
    }
}

impl Processes for Machine {
    fn running(&mut self) -> Vec<Running> {
        let at = self.seen.min(self.looks.len() - 1);
        self.seen += 1;
        self.looks[at].clone()
    }

    fn signal(&mut self, pid: Pid, _start: u64, ending: Ending) {
        self.sent.push((pid.as_u32(), ending));
    }
}

fn end(machine: &mut Machine, own: u32) {
    machine.end_tree(Pid::from_u32(10), Pid::from_u32(own));
}

#[test]
fn a_tree_is_stopped_whole_before_it_is_killed() {
    let mut machine = Machine::new(vec![vec![running(10, 1, 5), running(11, 10, 6)]]);
    end(&mut machine, 999);
    use Ending::{Kill, Stop};
    assert_eq!(
        machine.sent,
        [(10, Stop), (11, Stop), (10, Kill), (11, Kill)]
    );
}

/// A process started while the tree was being stopped is stopped at the next
/// look, and one already stopped isn't stopped again.
#[test]
fn a_process_found_at_a_later_look_is_stopped_once() {
    let first = vec![running(10, 1, 5)];
    let second = vec![running(10, 1, 5), running(11, 10, 6)];
    let mut machine = Machine::new(vec![first, second]);
    end(&mut machine, 999);
    let stopped: Vec<u32> = machine
        .sent
        .iter()
        .filter(|(_, ending)| *ending == Ending::Stop)
        .map(|(pid, _)| *pid)
        .collect();
    assert_eq!(stopped, [10, 11]);
}

#[test]
fn a_tree_that_keeps_growing_is_looked_at_eight_times_for_each_signal() {
    let looks = (0..40)
        .map(|n| {
            let mut listing = vec![running(10, 1, 5)];
            listing.extend((0..n).map(|i| running(100 + i, 10, 6)));
            listing
        })
        .collect();
    let mut machine = Machine::new(looks);
    end(&mut machine, 999);
    assert_eq!(machine.seen, 16);
}

#[test]
fn a_root_that_is_not_listed_is_signalled_nothing() {
    let mut machine = Machine::new(vec![vec![running(11, 10, 6)]]);
    end(&mut machine, 999);
    assert!(machine.sent.is_empty());
}

#[test]
fn the_caller_is_never_signalled() {
    let mut machine = Machine::new(vec![vec![running(10, 1, 5), running(11, 10, 6)]]);
    end(&mut machine, 11);
    assert!(machine.sent.iter().all(|(pid, _)| *pid == 10));
    assert_eq!(machine.sent.len(), 2);
}

#[test]
fn a_process_without_a_parent_joins_no_tree() {
    let mut tree = Tree::new(Pid::from_u32(10), 5);
    let mut orphan = running(11, 10, 6);
    orphan.parent = None;
    assert!(tree.grow(&[running(10, 1, 5), orphan]).is_empty());
}

#[test]
fn a_root_whose_number_another_process_has_grows_nothing() {
    let mut tree = Tree::new(Pid::from_u32(10), 5);
    assert!(
        tree.grow(&[running(10, 1, 50), running(11, 10, 51)])
            .is_empty()
    );
}

/// One process of a sampled machine.
fn observed(pid: u32, parent: u32, start: u64, memory: u64, cpu_ms: u64) -> Observed {
    Observed {
        process: running(pid, parent, start),
        exited: false,
        memory,
        cpu_ms,
    }
}

struct Table(Vec<Vec<Observed>>);

impl ProcessTable for Table {
    fn look(&mut self) -> Vec<Observed> {
        if self.0.is_empty() {
            Vec::new()
        } else {
            self.0.remove(0)
        }
    }
}

fn readings(looks: Vec<Vec<Observed>>) -> Vec<Option<(u64, u64)>> {
    let count = looks.len();
    let mut reader = Reader::over(Table(looks), 10);
    (0..count)
        .map(|_| reader.read().map(|s| (s.resident, s.cpu_ms)))
        .collect()
}

#[test]
fn a_reading_sums_the_tree_and_keeps_the_time_of_what_left() {
    let got = readings(vec![
        vec![
            observed(10, 1, 5, 100, 10),
            observed(11, 10, 6, 20, 7),
            observed(12, 1, 6, 1000, 1000),
        ],
        vec![observed(10, 1, 5, 90, 30)],
        // The number 11 belongs to a process outside the tree now.
        vec![observed(10, 1, 5, 90, 31), observed(11, 1, 90, 500, 500)],
    ]);
    assert_eq!(got, [Some((120, 17)), Some((90, 37)), Some((90, 38))]);
}

#[test]
fn an_absent_exited_or_replaced_root_has_no_reading() {
    let mut exited = observed(10, 1, 5, 0, 4);
    exited.exited = true;
    for (name, looks) in [
        ("absent", vec![vec![observed(11, 1, 5, 1, 1)]]),
        ("exited", vec![vec![exited]]),
    ] {
        assert_eq!(readings(looks), [None], "case: {name}");
    }
    let replaced = readings(vec![
        vec![observed(10, 1, 5, 1, 1)],
        vec![observed(10, 1, 70, 1, 1)],
    ]);
    assert_eq!(replaced, [Some((1, 1)), None]);
}

#[test]
fn cpu_times_name_each_process_by_number_and_start() {
    let mut reader = Reader::over(
        Table(vec![vec![
            observed(10, 1, 5, 1, 3),
            observed(11, 10, 6, 1, 4),
        ]]),
        10,
    );
    reader.read().unwrap();
    let times: Vec<_> = reader.cpu_times().collect();
    assert_eq!(
        times,
        [((Pid::from_u32(10), 5), 3), ((Pid::from_u32(11), 6), 4)]
    );
}

/// Samples one second apart, holding `values` of resident memory, and a
/// hundred milliseconds of processor time more in each.
fn seconds(start: Instant, values: &[u64]) -> Vec<Sample> {
    values
        .iter()
        .enumerate()
        .map(|(i, &resident)| Sample {
            at: start + Duration::from_secs(i as u64),
            resident,
            cpu_ms: 100 * i as u64,
        })
        .collect()
}

#[test]
fn no_samples_answer_nothing() {
    let at = Instant::now();
    assert_eq!(peak(&[]), None);
    assert_eq!(resident_at(&[], at), None);
    assert_eq!(resident_after(&[], at), None);
    assert_eq!(cpu_between(&[], at, at), None);
    assert_eq!(settled_after(&[], at), None);
}

#[test]
fn the_reading_at_an_instant_is_the_last_not_after_it() {
    let start = Instant::now();
    let samples = seconds(start + Duration::from_secs(1), &[10, 20, 30]);
    for (ms, expected) in [
        (999, None),
        (1000, Some(10)),
        (1999, Some(10)),
        (2000, Some(20)),
        (9000, Some(30)),
    ] {
        let at = start + Duration::from_millis(ms);
        assert_eq!(resident_at(&samples, at), expected, "ms: {ms}");
    }
}

#[test]
fn processor_time_needs_a_sample_at_both_ends_and_never_goes_negative() {
    let start = Instant::now();
    let samples = seconds(start, &[1, 1, 1]);
    let at = |s| start + Duration::from_secs(s);
    assert_eq!(cpu_between(&samples, at(0), at(2)), Some(0.2));
    assert_eq!(cpu_between(&samples, at(2), at(0)), Some(0.0));
    let early = start - Duration::from_millis(1);
    assert_eq!(cpu_between(&samples, early, at(2)), None);
}

/// Memory is stable when every sample of the next five seconds is within 2%
/// of the first, measured against the smaller of the two.
#[test]
fn memory_is_stable_within_two_percent_for_five_seconds() {
    let start = Instant::now();
    for (name, values, expected) in [
        ("flat", [100; 6], Some(100)),
        (
            "two percent above",
            [100, 102, 100, 100, 100, 102],
            Some(100),
        ),
        (
            "two percent below",
            [102, 100, 100, 100, 100, 100],
            Some(102),
        ),
        ("three percent", [100, 100, 103, 100, 100, 100], None),
        ("zero is never stable", [0; 6], None),
    ] {
        let samples = seconds(start, &values);
        assert_eq!(stable_after(&samples, start), expected, "case: {name}");
    }
    let short = seconds(start, &[100; 5]);
    assert_eq!(
        stable_after(&short, start),
        None,
        "four seconds are too few"
    );
}

#[test]
fn memory_settles_only_from_the_instant_asked_and_within_a_minute() {
    let start = Instant::now();
    let mut values: Vec<u64> = (0..=60).map(|i| 1000 + 100 * i).collect();
    values.extend([50; 10]);
    let samples = seconds(start, &values);
    assert_eq!(stable_after(&samples, start), None);
    // The last sample within a minute of the start is the 61st.
    assert_eq!(settled_after(&samples, start), Some(7000));
    let later = start + Duration::from_secs(61);
    assert_eq!(settled_after(&samples, later), Some(50));
}

#[test]
fn the_window_reading_cannot_come_from_the_previous_or_next_window() {
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    let samples = seconds(start, &[10, 20, 30]);
    use vlie_bench_harness::sampler::resident_in_window;
    assert_eq!(resident_in_window(&samples, at(0), at(1)), Some(20));
    assert_eq!(resident_in_window(&samples, at(1), at(1)), None);
    assert_eq!(resident_in_window(&samples, at(1), at(2)), Some(30));
    assert_eq!(resident_in_window(&samples, at(2), at(3)), None);
    assert_eq!(resident_in_window(&samples, at(3), at(2)), None);
}
