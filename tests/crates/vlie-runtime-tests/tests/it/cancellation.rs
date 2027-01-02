// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_runtime::cancellation::{
    carry, checkpoint, current, is_cancelled, is_checkpoint, is_scoped, scoped, scoped_call,
};

fn flag(stopped: bool) -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(stopped))
}

/// What the calling thread sees of its call: whether there is one, whether it
/// is stopped, and its state.
fn seen() -> (bool, bool, Option<u32>) {
    let state = current::<u32>().map(|state| *state);
    (is_scoped(), is_cancelled(), state)
}

const NO_CALL: (bool, bool, Option<u32>) = (false, false, None);

#[test]
fn a_checkpoint_unwinds_only_a_stopped_call() {
    checkpoint();
    let stop = flag(false);
    let passed = AtomicBool::new(false);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        scoped(stop.clone(), || {
            checkpoint();
            passed.store(true, Ordering::Relaxed);
            stop.store(true, Ordering::Relaxed);
            checkpoint();
            unreachable!("the call is stopped");
        })
    }));
    assert!(passed.load(Ordering::Relaxed));
    assert!(is_checkpoint(unwound.unwrap_err().as_ref()));
    assert_eq!(seen(), NO_CALL, "the unwind ends the call");
    checkpoint();
}

/// Who catches the unwind tells an interruption from a defect.
#[test]
fn a_panic_of_the_work_is_no_checkpoint() {
    let panicked = catch_unwind(|| scoped(flag(true), || panic!("a defect")));
    assert!(!is_checkpoint(panicked.unwrap_err().as_ref()));
}

#[test]
fn a_call_is_seen_while_it_runs() {
    assert_eq!(seen(), NO_CALL);
    assert_eq!(scoped(flag(false), seen), (true, false, None));
    assert_eq!(scoped(flag(true), seen), (true, true, None));
    assert_eq!(
        scoped_call(flag(false), Arc::new(7_u32), seen),
        (true, false, Some(7))
    );
    assert_eq!(
        scoped_call(flag(true), Arc::new(7_u32), seen),
        (true, true, Some(7))
    );
    assert_eq!(seen(), NO_CALL);
}

#[test]
fn a_state_is_given_only_as_the_type_it_has() {
    scoped_call(flag(false), Arc::new(7_u32), || {
        assert!(current::<u64>().is_none());
        assert_eq!(current::<u32>().as_deref(), Some(&7));
    });
}

/// A step of a call has a stop flag of its own and the state of the call. A
/// call inside another has both of its own.
#[test]
fn an_inner_scope_keeps_the_state_and_an_inner_call_replaces_it() {
    scoped_call(flag(false), Arc::new(1_u32), || {
        assert_eq!(scoped(flag(true), seen), (true, true, Some(1)));
        assert_eq!(seen(), (true, false, Some(1)));
        assert_eq!(
            scoped_call(flag(true), Arc::new(2_u32), seen),
            (true, true, Some(2))
        );
        assert_eq!(seen(), (true, false, Some(1)));
        let unwound = catch_unwind(|| scoped(flag(true), checkpoint));
        assert!(unwound.is_err());
        assert_eq!(seen(), (true, false, Some(1)), "also after an unwind");
    });
}

/// Another thread belongs to no call unless the work is carried there.
#[test]
fn carried_work_runs_in_the_call_it_was_handed_over_in() {
    let stop = flag(false);
    let (carried, plain) = scoped_call(stop.clone(), Arc::new(7_u32), || (carry(seen), seen));
    stop.store(true, Ordering::Relaxed);
    let thread = std::thread::spawn(move || {
        let inside = scoped_call(flag(false), Arc::new(8_u32), || (carried(), seen()));
        (inside, plain())
    });
    let ((carried, restored), plain) = thread.join().unwrap();
    assert_eq!(carried, (true, true, Some(7)), "stopped after the handover");
    assert_eq!(restored, (true, false, Some(8)));
    assert_eq!(plain, NO_CALL);
}

/// Work handed over outside every call doesn't end up in the call of the
/// worker that runs it.
#[test]
fn work_carried_from_no_call_runs_in_none() {
    let work = carry(seen);
    scoped(flag(true), || {
        assert_eq!(work(), NO_CALL);
        assert!(is_cancelled());
    });
}
