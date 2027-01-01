// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, TryLockError};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;
use vlie_xtask_core::slots::AgentBudget;

// The lock files are the real coordination boundary shared by independent
// processes. Observe the locks without exposing a guard's private fields.
fn locked_slots(dir: &Path) -> Vec<usize> {
    let mut locked = Vec::new();
    for entry in fs::read_dir(dir).unwrap().filter_map(Result::ok) {
        let name = entry.file_name();
        let Some(slot) = name
            .to_str()
            .and_then(|name| name.strip_prefix("build-slot-"))
            .and_then(|name| name.strip_suffix(".lock"))
            .and_then(|number| number.parse().ok())
        else {
            continue;
        };
        let file = File::options()
            .read(true)
            .write(true)
            .open(entry.path())
            .unwrap();
        match file.try_lock() {
            Ok(()) => file.unlock().unwrap(),
            Err(TryLockError::WouldBlock) => locked.push(slot),
            Err(err) => panic!("checking build slot: {err}"),
        }
    }
    locked.sort_unstable();
    locked
}

#[test]
fn budget_scales_fairly_across_parallel_agents_on_16_cores() {
    for (agents, expected) in [(1, 14), (2, 7), (4, 3), (8, 2), (16, 2)] {
        let dir = tempfile::tempdir().unwrap();
        let held: Vec<_> = (0..agents)
            .map(|_| AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap())
            .collect();
        assert_eq!(held.last().unwrap().jobs, expected);
        assert_eq!(held.last().unwrap().active_agents, agents);
    }
    let dir = tempfile::tempdir().unwrap();
    let _peers: Vec<_> = (0..3)
        .map(|_| AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap())
        .collect();
    let overridden = AgentBudget::acquire_in(dir.path(), 16, Some(6), None).unwrap();
    assert_eq!(overridden.jobs, 6);
    for (cores, slots) in [(16, 4), (8, 2), (4, 1), (32, 4)] {
        let dir = tempfile::tempdir().unwrap();
        let budget = AgentBudget::acquire_in(dir.path(), cores, None, None).unwrap();
        assert_eq!(budget.max_concurrent_builds, slots);
    }
}

#[test]
fn counts_live_peer_leases_and_cleans_stale_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    // Unlocked stale file from a dead agent.
    let stale = dir.join("agent-999999.lock");
    fs::write(&stale, "").unwrap();

    // Locked peer lease representing a running sibling agent.
    let peer_path = dir.join("agent-888888.lock");
    let peer = File::create(&peer_path).unwrap();
    peer.lock().unwrap();

    let budget = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
    assert_eq!(budget.active_agents, 2);
    assert_eq!(budget.jobs, 7);
    assert!(!stale.exists(), "stale unlocked lease should be removed");

    drop(budget);
    drop(peer);
}

/// A lease that another run takes for a dead one is unlinked, and later
/// runs then count too few agents.
#[test]
fn a_lease_taken_during_a_count_stays_visible() {
    const AGENTS: usize = 16;
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..20 {
        let start = std::sync::Barrier::new(AGENTS);
        std::thread::scope(|scope| {
            let agents: Vec<_> = (0..AGENTS)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap()
                    })
                })
                .collect();
            let held: Vec<_> = agents.into_iter().map(|a| a.join().unwrap()).collect();
            let next = AgentBudget::acquire_in(dir.path(), 16, None, None).unwrap();
            assert_eq!(next.active_agents, held.len() + 1);
        });
    }
}

#[test]
fn a_count_that_is_no_positive_number_is_an_error() {
    const CHILD: &str = "VLIE_SLOTS_COUNT_CHILD";
    if let Some(value) = std::env::var_os(CHILD) {
        match AgentBudget::acquire(None) {
            Ok(budget) => {
                assert_eq!(value, " 6 ");
                assert_eq!(budget.jobs, 6);
            }
            Err(error) => {
                assert_ne!(value, " 6 ");
                assert!(error.to_string().contains("VLIE_VERIFY_JOBS"), "{error}");
            }
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for value in [" 6 ", "", "0", "-1", "four", "4 jobs"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "slots_api::a_count_that_is_no_positive_number_is_an_error",
            ])
            .env(CHILD, value)
            .env("VLIE_VERIFY_JOBS", value)
            .env("VLIE_AGENT_SLOTS_DIR", dir.path())
            .env_remove("VLIE_MAX_CONCURRENT_BUILDS")
            .output()
            .unwrap();
        assert!(output.status.success(), "{value:?}: {output:?}");
    }
}

#[test]
fn multiple_budgets_in_same_process_get_distinct_leases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    let b1 = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
    let b2 = AgentBudget::acquire_in(&dir, 16, None, None).unwrap();
    let leases = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("agent-"))
        .count();
    assert_eq!(leases, 2);
    assert_eq!(b2.active_agents, 2);
    drop(b2);
    drop(b1);
}

#[test]
fn waiting_build_can_take_either_slot_when_it_opens() {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    let budget = AgentBudget::acquire_in(&dir, 16, None, Some(2)).unwrap();
    for index in 0..2 {
        let first = budget.acquire_build_slot().unwrap();
        let first_index = locked_slots(&dir)[0];
        let mut held = vec![first, budget.acquire_build_slot().unwrap()];
        let second_index = locked_slots(&dir)
            .into_iter()
            .find(|&slot| slot != first_index)
            .unwrap();
        let slots = [first_index, second_index];
        std::thread::scope(|scope| {
            // One result from the waiter. Keep the guard alive until we inspect it.
            let (tx, rx) = sync_channel(1);
            let budget = &budget;
            scope.spawn(move || tx.send(budget.acquire_build_slot().unwrap()).unwrap());
            assert!(matches!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout)
            ));
            let released = held.remove(index);
            let slot = slots[index];
            drop(released);
            let result = rx.recv_timeout(Duration::from_secs(2));
            // Unblock a waiter stuck on the other slot before joining it.
            drop(held);
            let _acquired = result.expect("waiter missed the available slot");
            assert_eq!(locked_slots(&dir), [slot]);
        });
    }
    drop(budget);
}

#[test]
fn build_slot_guard_acquires_distinct_slots() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    let budget = AgentBudget::acquire_in(&dir, 16, None, Some(2)).unwrap();
    let g1 = budget.acquire_build_slot().unwrap();
    let g2 = budget.acquire_build_slot().unwrap();
    assert_eq!(locked_slots(&dir), [0, 1]);
    drop(g1);
    drop(g2);
    drop(budget);
}

/// Polling opens one slot file at a time, so a slot count far above the
/// process descriptor limit still acquires a free slot.
#[cfg(unix)]
#[test]
fn acquires_build_slot_under_low_descriptor_limit() {
    const CHILD_ENV: &str = "VLIE_SLOTS_FD_LIMIT_CHILD";
    const TEST_NAME: &str = "slots_api::acquires_build_slot_under_low_descriptor_limit";
    const DESCRIPTOR_LIMIT: usize = 16;
    const SLOTS: usize = 4 * DESCRIPTOR_LIMIT;

    if let Some(dir) = std::env::var_os(CHILD_ENV) {
        let dir = PathBuf::from(dir);
        let budget = AgentBudget::acquire_in(&dir, 16, None, Some(SLOTS)).unwrap();
        let _guard = budget.acquire_build_slot().unwrap();
        let locked = locked_slots(&dir);
        assert_eq!(locked.len(), 1);
        assert!(locked[0] < SLOTS);
        fs::write(dir.join("acquired"), locked[0].to_string()).unwrap();
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    let exe = std::env::current_exe().unwrap();
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "ulimit -n {DESCRIPTOR_LIMIT} && exec \"$0\" \"$@\""
        ))
        .arg(&exe)
        .args([TEST_NAME, "--exact", "--test-threads=1", "--quiet"])
        .env(CHILD_ENV, &dir)
        .output()
        .unwrap();
    // The marker proves the child ran this test rather than matching none.
    let marker = dir.join("acquired");
    let acquired = marker.exists();
    assert!(
        output.status.success(),
        "child under ulimit -n {DESCRIPTOR_LIMIT} failed: {}\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        acquired,
        "child under ulimit -n {DESCRIPTOR_LIMIT} acquired no slot"
    );
}

#[test]
fn waiter_claims_any_slot_that_frees_up_first() {
    let dir = tempfile::tempdir().unwrap();
    let budget = AgentBudget::acquire_in(dir.path(), 16, None, Some(3)).unwrap();
    let first = budget.acquire_build_slot().unwrap();
    let hashed = locked_slots(dir.path())[0];
    let second = budget.acquire_build_slot().unwrap();
    let third = budget.acquire_build_slot().unwrap();
    let freed = (hashed + 1) % 3;
    assert!(
        budget.try_acquire_build_slot().unwrap().is_none(),
        "all slots are busy"
    );
    // The second acquisition visits the slot after the hashed one.
    drop(second);
    let guard = budget
        .try_acquire_build_slot()
        .unwrap()
        .expect("waiter must claim the freed non-hashed slot");
    drop(first);
    drop(third);
    assert_eq!(locked_slots(dir.path()), [freed]);
    drop(guard);
}
