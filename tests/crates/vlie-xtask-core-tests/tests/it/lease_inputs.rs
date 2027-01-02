// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;
use std::time::Duration;

use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_locks::ScriptedLocks;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_core::locks::{LockAccess, LockError, LockMode, LockState};
use vlie_xtask_core::slots::{AgentBudget, AgentConfig, LeaseIdentity};

fn configuration() -> AgentConfig {
    AgentConfig {
        directory: "slots".into(),
        total_cpus: 16,
        jobs_override: None,
        max_builds_override: Some(2),
    }
}

fn identity() -> LeaseIdentity {
    LeaseIdentity::new(" /host! ", 4, 5, 6)
}

fn unpublished_lease() -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    // The successful scripted creation of the temporary lock file leaves
    // this directory entry behind for the publication operation to rename.
    files.put_file("slots/new-host-4-5-6.lock", []);
    files
}

#[test]
fn lease_publication_counts_only_published_peers_and_cleans_unlocked_entries() {
    let mut files = unpublished_lease();
    for name in [
        "agent-live.lock",
        "agent-stale.lock",
        "agent-unreadable.lock",
        "new-peer.lock",
        "foo",
        "agent-other",
    ] {
        files.put_file(Path::new("slots").join(name), []);
    }
    let locks = ScriptedLocks::new([
        Ok(LockState::Held(1)),
        Ok(LockState::Busy),
        Ok(LockState::Held(2)),
        Err(LockError::Open(io::ErrorKind::PermissionDenied.into())),
    ]);
    {
        let budget =
            AgentBudget::acquire_with(&mut files, locks.clone(), configuration(), identity())
                .unwrap();
        assert_eq!(budget.active_agents, 3);
        assert_eq!(budget.jobs, 4);
        assert_eq!(budget.max_concurrent_builds, 2);
        let calls = locks.requests();
        assert_eq!(calls[0].access, LockAccess::New);
        assert_eq!(calls[0].mode, LockMode::Wait);
        assert_eq!(calls[0].path, Path::new("slots/new-host-4-5-6.lock"));
        assert_eq!(calls.len(), 4);
        assert_eq!(&*locks.released(), [2]);
    }
    assert!(
        files
            .entry_kind(Path::new("slots/agent-host-4-5-6.lock"))
            .is_err()
    );
    assert!(
        files
            .entry_kind(Path::new("slots/new-host-4-5-6.lock"))
            .is_err()
    );
    assert!(
        files
            .entry_kind(Path::new("slots/agent-stale.lock"))
            .is_err()
    );
    assert!(files.entry_kind(Path::new("slots/agent-live.lock")).is_ok());
    assert!(files.entry_kind(Path::new("slots/new-peer.lock")).is_ok());
    assert_eq!(&*locks.released(), [2, 1]);
}

#[test]
fn a_failed_lease_publication_releases_and_discards_the_reserved_name() {
    let mut files = unpublished_lease();
    files.set_failure(
        FileOperation::Rename,
        "slots/agent-host-4-5-6.lock",
        io::ErrorKind::PermissionDenied,
    );
    let locks = ScriptedLocks::new([Ok(LockState::Held(11))]);
    let error = AgentBudget::acquire_with(&mut files, locks.clone(), configuration(), identity())
        .err()
        .unwrap();
    assert!(error.to_string().contains("creating agent lease"));
    assert!(
        files
            .entry_kind(Path::new("slots/new-host-4-5-6.lock"))
            .is_err()
    );
    assert_eq!(&*locks.released(), [11]);
}

#[test]
fn a_failed_lease_lock_removes_only_a_name_it_reserved() {
    let path = Path::new("slots/new-host-4-5-6.lock");
    for (error, name_remains) in [
        (
            LockError::Acquire(io::ErrorKind::PermissionDenied.into()),
            false,
        ),
        (LockError::Open(io::ErrorKind::AlreadyExists.into()), true),
    ] {
        let mut files = unpublished_lease();
        let locks = ScriptedLocks::new([Err(error)]);
        assert!(AgentBudget::acquire_with(&mut files, locks, configuration(), identity()).is_err());
        assert_eq!(files.entry_kind(path).is_ok(), name_remains);
    }
}

#[test]
fn a_slot_poller_visits_each_slot_before_backoff_and_ignores_interruptions() {
    let mut files = unpublished_lease();
    let locks = ScriptedLocks::new([
        Ok(LockState::Held(1)),
        Ok(LockState::Busy),
        Err(LockError::Acquire(io::ErrorKind::Interrupted.into())),
        Ok(LockState::Busy),
        Ok(LockState::Held(2)),
    ]);
    let budget =
        AgentBudget::acquire_with(&mut files, locks.clone(), configuration(), identity()).unwrap();
    let mut pauses = Vec::new();
    let guard = budget
        .acquire_build_slot_with(|delay| pauses.push(delay))
        .unwrap();
    let calls = locks.requests();
    assert_eq!(calls.len(), 5);
    assert_ne!(calls[1].path, calls[2].path);
    assert_eq!(calls[1].path, calls[3].path);
    assert_eq!(calls[2].path, calls[4].path);
    assert!(
        calls[1..]
            .iter()
            .all(|call| call.access == LockAccess::Create && call.mode == LockMode::Try)
    );
    assert_eq!(pauses.len(), 1);
    assert!((Duration::from_millis(50)..=Duration::from_millis(100)).contains(&pauses[0]));
    drop(guard);
    assert_eq!(&*locks.released(), [2]);
}

#[test]
fn a_fatal_slot_error_does_not_wait_or_open_another_slot() {
    let mut files = unpublished_lease();
    let locks = ScriptedLocks::new([
        Ok(LockState::Held(1)),
        Err(LockError::Open(io::ErrorKind::PermissionDenied.into())),
    ]);
    let budget =
        AgentBudget::acquire_with(&mut files, locks.clone(), configuration(), identity()).unwrap();
    assert!(
        budget
            .acquire_build_slot_with(|_| panic!("a fatal error must stop polling"))
            .is_err()
    );
    assert_eq!(locks.requests().len(), 2);
}
