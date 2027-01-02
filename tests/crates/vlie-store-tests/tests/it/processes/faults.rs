// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Faults that aren't the store's, which end the process as they would
//! without one.

use std::os::fd::AsRawFd as _;
use std::process::Stdio;

use vlie_store::Table;

use super::{asked, child};
use crate::support::{page_size, small};

/// Reads a page that isn't there, in a mapping of its own and during a read of
/// the store, with handlers for both signals in place from before the store
/// was opened.
#[test]
fn child_fault_elsewhere() {
    let Some((dir, denied)) = asked("faults::child_fault_elsewhere") else {
        return;
    };
    extern "C" fn previous_bus(_: libc::c_int) {
        // SAFETY: _exit is async-signal-safe and terminates only this subprocess.
        unsafe { libc::_exit(42) }
    }
    extern "C" fn previous_segv(_: libc::c_int) {
        // SAFETY: as above. Distinct codes detect crossed handlers.
        unsafe { libc::_exit(43) }
    }
    let handlers = [
        (libc::SIGBUS, previous_bus as extern "C" fn(libc::c_int)),
        (libc::SIGSEGV, previous_segv),
    ];
    for (signal, handler) in handlers {
        // SAFETY: this child installs both handlers before opening its only store.
        unsafe { libc::signal(signal, handler as *const () as libc::sighandler_t) };
    }
    let store = small().open(&dir).unwrap();
    store
        .write(|w| w.put_raw(Table::Stubs, b"key", b"v"))
        .unwrap();
    let empty = tempfile::tempfile().unwrap();
    let access = if denied == 1 {
        libc::PROT_NONE
    } else {
        libc::PROT_READ
    };
    store.get_each_with(Table::Stubs, &[b"key"], |_| {
        // SAFETY: the child deliberately faults within its own mapping.
        // The empty file raises SIGBUS. On Linux, PROT_NONE raises SIGSEGV
        // before the kernel consults the file.
        unsafe {
            let page = libc::mmap(
                std::ptr::null_mut(),
                page_size(),
                access,
                libc::MAP_SHARED,
                empty.as_raw_fd(),
                0,
            );
            assert_ne!(page, libc::MAP_FAILED);
            page.cast::<u8>().read_volatile();
        }
    });
    panic!("a fault outside the store did not reach the previous handler");
}

#[test]
fn a_fault_in_an_unrelated_mapping_reaches_the_previous_handler() {
    let dir = tempfile::tempdir().unwrap();
    let code = |denied: u32| {
        let mut child = child("faults::child_fault_elsewhere", dir.path(), denied);
        child.stdout(Stdio::null()).status().unwrap().code()
    };
    assert_eq!(code(0), Some(42));
    if cfg!(target_os = "linux") {
        assert_eq!(code(1), Some(43));
    }
}
