// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::isolation::{catch, is_isolated};

#[test]
fn a_panic_inside_catch_is_isolated_and_the_mark_ends_with_it() {
    assert!(!is_isolated());
    let seen = catch(is_isolated);
    assert_eq!(seen.ok(), Some(true));
    assert!(catch(|| -> () { panic!("caught") }).is_err());
    assert!(!is_isolated());
}

#[test]
fn boundaries_nest() {
    let seen = catch(|| {
        let _ = catch(|| ());
        is_isolated()
    });
    assert_eq!(seen.ok(), Some(true));
}

/// The hook that ends the process on a panic runs before the unwind, on the
/// thread that panics. It must see there whether the panic is recovered.
#[test]
fn the_panic_hook_sees_the_boundary_of_its_own_thread() {
    use std::sync::mpsc::channel;

    thread_local! {
        static SEEN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        SEEN.set(Some(is_isolated()));
        previous(info);
    }));
    let (sender, receiver) = channel();
    let caught = catch(|| {
        std::thread::spawn(move || {
            let caught = std::panic::catch_unwind(|| panic!("outside every boundary"));
            assert!(caught.is_err());
            sender.send(SEEN.get()).unwrap();
        })
        .join()
        .unwrap();
        panic!("inside the boundary")
    });
    assert!(caught.is_err());
    assert_eq!(receiver.recv().unwrap(), Some(false));
    assert_eq!(SEEN.get(), Some(true));
}

/// The payload is the one of the panic, which a caller reports.
#[test]
fn catch_returns_the_result_or_the_payload() {
    assert_eq!(catch(|| 7).unwrap(), 7);
    let payload = catch(|| std::panic::panic_any(7_u32)).unwrap_err();
    assert_eq!(payload.downcast_ref::<u32>(), Some(&7));
    assert!(!is_isolated());
}
