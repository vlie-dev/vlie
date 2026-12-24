// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Windows link between `vlie` and the engine it started.
//!
//! The console delivers Ctrl+C and Ctrl+Break to every process attached to it,
//! but one that arrives while the engine is still starting can miss it. The
//! client therefore also records each in a manual-reset event the engine
//! inherits: it stays set, so the engine sees it whenever it starts to wait
//! (`REQ-8265`). The engine waits on the client's process too, and ends itself
//! when the client does.
//!
//! The few `kernel32` functions are declared here, because the client depends
//! on no crate beyond `clap` and `serde_json`.

use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use super::Handoff;

/// The exit status of a process ended by Ctrl+C or Ctrl+Break
/// (`STATUS_CONTROL_C_EXIT`).
pub const INTERRUPTED_EXIT: i32 = 0xC000_013A_u32.cast_signed();

const CTRL_C_EVENT: u32 = 0;
const CTRL_BREAK_EVENT: u32 = 1;
const SYNCHRONIZE: u32 = 0x0010_0000;
const INFINITE: u32 = u32::MAX;
const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit_handle: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
    fn CreateEventW(
        attributes: *const SecurityAttributes,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn OpenProcess(access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn WaitForMultipleObjects(
        count: u32,
        handles: *const *mut c_void,
        wait_all: i32,
        milliseconds: u32,
    ) -> u32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn GetCurrentProcess() -> *mut c_void;
    fn TerminateProcess(process: *mut c_void, exit_code: u32) -> i32;
}

/// The client's event, null until [`claim_interrupts`] creates it.
static EVENT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Set in the client by a console interrupt, and in the engine by the
/// client's event.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Records Ctrl+C and Ctrl+Break, so they don't end the client.
unsafe extern "system" fn record_interrupt(event: u32) -> i32 {
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        return 0;
    }
    INTERRUPTED.store(true, Ordering::SeqCst);
    let handle = EVENT.load(Ordering::SeqCst);
    if !handle.is_null() {
        // SAFETY: a non-null handle is the event `claim_interrupts` created
        // and never closes.
        unsafe { SetEvent(handle) };
    }
    1
}

/// Takes over Ctrl+C and Ctrl+Break for the rest of the client's life and
/// returns the handoff the engine needs to hear of them.
///
/// # Errors
///
/// Fails when the event or the console handler can't be set up.
pub fn claim_interrupts() -> io::Result<Handoff> {
    let attributes = SecurityAttributes {
        // The structure's size is a few machine words.
        length: size_of::<SecurityAttributes>() as u32,
        descriptor: std::ptr::null_mut(),
        inherit_handle: 1,
    };
    // SAFETY: `attributes` is a valid `SECURITY_ATTRIBUTES` for the call, and
    // the event has no name.
    let event = unsafe { CreateEventW(&raw const attributes, 1, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `OpenProcess` takes no pointer. The handle it returns names
    // this process and is inherited by the engine.
    let process = unsafe { OpenProcess(SYNCHRONIZE, 1, std::process::id()) };
    if process.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: `event` is the handle created above, which nothing else
        // holds yet.
        unsafe { CloseHandle(event) };
        return Err(error);
    }
    // Both handles stay open until the process ends: the handler reads the
    // event, and the engine waits on the process.
    EVENT.store(event, Ordering::SeqCst);
    // SAFETY: the handler is a `static` function that touches only statics, so
    // it is valid for the rest of the process on any thread.
    if unsafe { SetConsoleCtrlHandler(Some(record_interrupt), 1) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Handoff {
        client_build_id: None,
        client_process: Some(process.addr()),
        interrupt_event: Some(event.addr()),
    })
}

/// Whether an interrupt has been recorded.
#[must_use]
pub fn client_interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// In the engine, waits on a thread of its own for the client named by
/// `handoff` to end or to report an interrupt. A handoff naming no client
/// does nothing.
///
/// The engine ends at once when the client is gone. An interrupt ends it too,
/// with [`INTERRUPTED_EXIT`], unless `survives_interrupt`: then it is only
/// recorded for [`client_interrupted`].
///
/// # Errors
///
/// Fails when the waiting thread can't start.
pub fn follow_client(handoff: &Handoff, survives_interrupt: bool) -> io::Result<()> {
    let (Some(client), Some(event)) = (handoff.client_process, handoff.interrupt_event) else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name("client".to_owned())
        .spawn(move || wait_on_client(client, event, survives_interrupt))?;
    Ok(())
}

/// Ends this process as a kill would: the client that started it is what its
/// run was for.
fn end(exit_code: i32) {
    // SAFETY: the pseudo handle of this process is always valid.
    unsafe { TerminateProcess(GetCurrentProcess(), exit_code.cast_unsigned()) };
}

/// `client` and `event` are the values of the two handles this process
/// inherited. A value that names no handle fails the wait, which ends the
/// engine as a lost client does.
fn wait_on_client(client: usize, event: usize, survives_interrupt: bool) {
    let client = std::ptr::without_provenance_mut(client);
    let handles = [client, std::ptr::without_provenance_mut(event)];
    // SAFETY: `handles` holds the two values its length states, and the call
    // only fails on one that names no handle.
    let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
    if woke != WAIT_OBJECT_0 + 1 {
        return end(2);
    }
    INTERRUPTED.store(true, Ordering::SeqCst);
    if !survives_interrupt {
        return end(INTERRUPTED_EXIT);
    }
    // SAFETY: as above, a value naming no handle only fails the call.
    unsafe { WaitForSingleObject(client, INFINITE) };
    end(2);
}
