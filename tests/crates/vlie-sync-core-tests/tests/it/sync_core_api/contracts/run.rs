// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_core::run::{LockFile, Waiter, try_acquire_sync_lock};

    #[test]
    fn local_waiters_keep_arrival_order_and_leave_when_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let key = LockFile::open(dir.path()).unwrap().queue_key();
        let first = Waiter::new(key.clone());
        let second = Waiter::new(key.clone());
        let third = Waiter::new(key);
        assert!(first.is_first());
        assert!(!second.is_first());
        assert!(!third.is_first());
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_none());
        drop(second);
        assert!(first.is_first());
        assert!(!third.is_first());
        drop(first);
        assert!(third.is_first());
        drop(third);
        assert!(try_acquire_sync_lock(dir.path()).unwrap().is_some());
    }
}
