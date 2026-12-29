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
//! The daemon links each worker to itself the same way, with one event per
//! call ([`WorkerLink`]). A worker has a console of its own, without a window,
//! which the build tools it runs share. It repeats an interrupt there, so they
//! hear of it as in a terminal, and a build tool's daemon, which left the
//! console, doesn't. A process that is just starting would miss it, so the
//! worker stays until the others have ended and interrupts each that joins.
//!
//! The few `kernel32` functions are declared here, because the client needs no
//! more of the platform than these.

use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use super::Handoff;

/// The exit status of a process ended by Ctrl+C or Ctrl+Break
/// (`STATUS_CONTROL_C_EXIT`).
pub const INTERRUPTED_EXIT: i32 = 0xC000_013A_u32.cast_signed();

const CTRL_C_EVENT: u32 = 0;
const CTRL_BREAK_EVENT: u32 = 1;
const SYNCHRONIZE: u32 = 0x0010_0000;
const INFINITE: u32 = u32::MAX;
const HANDLE_FLAG_INHERIT: u32 = 1;
/// `STD_INPUT_HANDLE`, `STD_OUTPUT_HANDLE` and `STD_ERROR_HANDLE`.
const STANDARD_STREAMS: [u32; 3] = [
    (-10_i32).cast_unsigned(),
    (-11_i32).cast_unsigned(),
    (-12_i32).cast_unsigned(),
];
const WAIT_OBJECT_0: u32 = 0;

/// How long a worker waits for the build tools on its console to end. The
/// daemon kills a worker that takes five seconds.
const TOOL_PATIENCE: Duration = Duration::from_secs(3);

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
    fn GenerateConsoleCtrlEvent(event: u32, process_group: u32) -> i32;
    fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetStdHandle(stream: u32) -> *mut c_void;
    fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    fn TerminateProcess(process: *mut c_void, exit_code: u32) -> i32;
}

#[link(name = "api-ms-win-core-handle-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn CompareObjectHandles(first: *mut c_void, second: *mut c_void) -> i32;
}

/// The client's event, null until [`claim_interrupts`] creates it.
static EVENT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Set in the client by a console interrupt, and in the engine by the
/// client's event.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Set in a worker while it interrupts the processes on its console. It gets
/// each of those interrupts too, and ends only after them.
static INTERRUPTING: AtomicBool = AtomicBool::new(false);

/// Records Ctrl+C and Ctrl+Break, so they don't end the client.
unsafe extern "system" fn record_interrupt(event: u32) -> i32 {
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        return 0;
    }
    INTERRUPTED.store(true, Ordering::SeqCst);
    let handle = EVENT.load(Ordering::SeqCst);
    if !handle.is_null() {
        // SAFETY: a non-null handle is the event `claim_interrupts` created
        // and keeps open for the rest of the process; the failure path clears
        // `EVENT` before closing it while no handler is registered.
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
    let (process, event) = inheritable_link()?;
    // Once the handler is registered, both handles stay open until the process
    // ends: the handler reads the event, and the engine waits on the process.
    EVENT.store(event, Ordering::SeqCst);
    // SAFETY: the handler is a `static` function that touches only statics, so
    // it is valid for the rest of the process on any thread.
    // Unreachable in unit tests: `SetConsoleCtrlHandler` with a valid static
    // function pointer fails only under kernel handle exhaustion or teardown.
    if unsafe { SetConsoleCtrlHandler(Some(record_interrupt), 1) } == 0 {
        let error = io::Error::last_os_error();
        EVENT.store(std::ptr::null_mut(), Ordering::SeqCst);
        // SAFETY: `SetConsoleCtrlHandler` failed, so no handler reads `event`,
        // and neither handle has been handed to a child process.
        unsafe {
            CloseHandle(process);
            CloseHandle(event);
        }
        return Err(error);
    }
    Ok(Handoff {
        client_process: Some(process.addr()),
        interrupt_event: Some(event.addr()),
        ..Handoff::default()
    })
}

/// A handle of this process and a new manual-reset event, both of which a
/// child process inherits.
fn inheritable_link() -> io::Result<(*mut c_void, *mut c_void)> {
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
    Ok((process, event))
}

/// The daemon's link to one worker: the worker ends with the daemon, and hears
/// of an interrupt through an event of its own.
#[derive(Debug)]
pub struct WorkerLink {
    process: usize,
    event: usize,
}

impl WorkerLink {
    /// Creates the link, before the worker starts.
    ///
    /// # Errors
    ///
    /// Fails when the process or the event can't be opened.
    pub fn new() -> io::Result<Self> {
        let (process, event) = inheritable_link()?;
        Ok(Self {
            process: process.expose_provenance(),
            event: event.expose_provenance(),
        })
    }

    /// The part of the handoff that names the link to the worker that inherits
    /// it.
    #[must_use]
    pub fn handoff(&self) -> Handoff {
        Handoff {
            client_process: Some(self.process),
            interrupt_event: Some(self.event),
            ..Handoff::default()
        }
    }

    /// Interrupts the worker, as Ctrl+C on its console would.
    pub fn interrupt(&self) {
        // SAFETY: the event was created by `new` and stays open until `self`
        // drops.
        unsafe { SetEvent(std::ptr::with_exposed_provenance_mut(self.event)) };
    }
}

impl Drop for WorkerLink {
    fn drop(&mut self) {
        for handle in [self.process, self.event] {
            // SAFETY: both handles were opened by `new` and are closed only
            // here.
            unsafe { CloseHandle(std::ptr::with_exposed_provenance_mut(handle)) };
        }
    }
}

/// Keeps this process's standard streams out of the processes it starts from
/// here on, except where a start passes one on by name.
///
/// Windows hands a child every inheritable handle, and a daemon that held the
/// client's standard output would keep a pipe's reader waiting for its end.
pub fn withhold_streams() {
    for stream in STANDARD_STREAMS {
        // SAFETY: neither call takes a pointer to memory, and one given a
        // handle that names nothing only fails.
        unsafe { SetHandleInformation(GetStdHandle(stream), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Whether standard output and standard error lead to one open file, pipe or
/// console.
#[must_use]
pub fn outputs_are_one() -> bool {
    use std::io::IsTerminal as _;

    // A process has one console, though its two handles may differ.
    if io::stdout().is_terminal() && io::stderr().is_terminal() {
        return true;
    }
    let [_, stdout, stderr] = STANDARD_STREAMS;
    // SAFETY: neither function takes a pointer to memory, and a handle that
    // names nothing only fails the comparison.
    unsafe { CompareObjectHandles(GetStdHandle(stdout), GetStdHandle(stderr)) != 0 }
}

/// Whether an interrupt has been recorded.
#[must_use]
pub fn client_interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// Ends an engine on a console interrupt without running process-exit
/// cleanup while another thread may be blocked in a synchronous pipe read.
unsafe extern "system" fn end_on_interrupt(event: u32) -> i32 {
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        return 0;
    }
    if !INTERRUPTING.load(Ordering::SeqCst) {
        end(INTERRUPTED_EXIT);
    }
    1
}

/// In the engine, waits on a thread of its own for the client named by
/// `handoff` to end or to report an interrupt. A handoff naming no client
/// does nothing.
///
/// The engine ends at once when the client is gone. An interrupt ends it too,
/// with [`INTERRUPTED_EXIT`], unless `survives_interrupt`: then it is only
/// recorded for [`client_interrupted`]. A daemon's worker passes both on to
/// the processes on its console, and gives them time to end.
///
/// # Errors
///
/// Fails when the console handler or waiting thread cannot be installed.
pub fn follow_client(handoff: &Handoff, survives_interrupt: bool) -> io::Result<()> {
    let (Some(client), Some(event)) = (handoff.client_process, handoff.interrupt_event) else {
        return Ok(());
    };
    let worker = handoff.daemon_process.is_some();
    if worker {
        // Whether Ctrl+C is ignored is inherited, and the daemon's starter may
        // have ignored it.
        // SAFETY: a null handler takes no pointer, and `FALSE` restores the
        // default processing.
        unsafe { SetConsoleCtrlHandler(None, 0) };
    }
    if !survives_interrupt {
        // The default console handler calls ExitProcess. Use the same
        // termination as the handoff event to avoid cleanup with pending I/O.
        // SAFETY: the handler is a static function valid on any thread.
        if unsafe { SetConsoleCtrlHandler(Some(end_on_interrupt), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    std::thread::Builder::new()
        .name("client".to_owned())
        .spawn(move || wait_on_client(client, event, survives_interrupt, worker))?;
    Ok(())
}

/// Terminates this process with the given exit code, canceling pending I/O
/// without running process-exit cleanup on threads blocked in that I/O.
pub fn end(exit_code: i32) {
    // SAFETY: the pseudo handle of this process is always valid.
    unsafe { TerminateProcess(GetCurrentProcess(), exit_code.cast_unsigned()) };
}

/// The processes on this process's console, itself included.
fn console_processes() -> Vec<u32> {
    let mut processes = vec![0; 16];
    loop {
        let room = u32::try_from(processes.len()).unwrap_or(u32::MAX);
        // SAFETY: `processes` has room for as many IDs as the call is told.
        let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), room) };
        // A list that is too short is left as it is.
        let filled = count <= room;
        processes.resize(count as usize, 0);
        if filled {
            return processes;
        }
    }
}

/// Presses Ctrl+C on this console, which is a worker's own, and waits up to
/// [`TOOL_PATIENCE`] for the other processes on it to end. One that was still
/// starting didn't hear of it, so each that joins the console later is
/// interrupted too.
fn interrupt_console() {
    INTERRUPTING.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + TOOL_PATIENCE;
    let mut told = Vec::new();
    loop {
        let processes = console_processes();
        if told.is_empty() || processes.iter().any(|process| !told.contains(process)) {
            // SAFETY: the call takes no pointer. Group 0 is every process on
            // the console.
            unsafe { GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) };
        }
        if processes.len() <= 1 || Instant::now() >= deadline {
            return;
        }
        told = processes;
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `client` and `event` are the values of the two handles this process
/// inherited. A value that names no handle fails the wait, which ends the
/// engine as a lost client does.
fn wait_on_client(client: usize, event: usize, survives_interrupt: bool, worker: bool) {
    let client = std::ptr::without_provenance_mut(client);
    let handles = [client, std::ptr::without_provenance_mut(event)];
    // SAFETY: `handles` holds the two values its length states, and the call
    // only fails on one that names no handle.
    let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
    if woke != WAIT_OBJECT_0 + 1 {
        if worker {
            interrupt_console();
        }
        return end(2);
    }
    INTERRUPTED.store(true, Ordering::SeqCst);
    if worker {
        interrupt_console();
    }
    if !survives_interrupt {
        return end(INTERRUPTED_EXIT);
    }
    // SAFETY: as above, a value naming no handle only fails the call.
    unsafe { WaitForSingleObject(client, INFINITE) };
    end(2);
}
