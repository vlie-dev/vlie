// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! System calls that fail on one thread, for the error paths that no file,
//! permission or limit brings about.
//!
//! A filter of the kernel answers the named calls with an error before they
//! do anything, so the code under test and the libraries below it run
//! unchanged. A filter can't be taken off, so it lives on a thread that ends
//! with the work.

use std::ffi::{c_int, c_long};

/// One system call that fails.
#[derive(Copy, Clone, Debug)]
pub struct Fault {
    call: c_long,
    argument: Option<(u32, u32)>,
    error: c_int,
}

impl Fault {
    /// Every call numbered `call`, one of the `libc::SYS_*`, fails with the
    /// error number `error`.
    pub const fn new(call: c_long, error: c_int) -> Self {
        Self {
            call,
            argument: None,
            error,
        }
    }

    /// The call fails only when the low half of its argument at `index` is
    /// `value`.
    pub const fn when(self, index: u32, value: u32) -> Self {
        Self {
            argument: Some((index, value)),
            ..self
        }
    }
}

/// Runs `work` on a thread whose calls fail as `faults` says.
pub fn failing<T: Send>(faults: &[Fault], work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                inject(faults);
                work()
            })
            .join()
    })
    .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

/// Makes the calls of `faults` fail on the calling thread until it ends.
///
/// # Panics
/// If the kernel refuses the filter.
pub fn inject(faults: &[Fault]) {
    const NUMBER: u32 = std::mem::offset_of!(libc::seccomp_data, nr) as u32;
    const ARGUMENTS: u32 = std::mem::offset_of!(libc::seccomp_data, args) as u32;
    let load = |offset| statement(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, offset);
    let answer = |action| statement(libc::BPF_RET | libc::BPF_K, action);
    // Leaves out the next `count` instructions unless the loaded word is `k`.
    let unless = |k, count| libc::sock_filter {
        jf: count,
        ..statement(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, k)
    };
    let mut program = Vec::new();
    for fault in faults {
        let number = u32::try_from(fault.call).expect("a call has a small number");
        let error = answer(libc::SECCOMP_RET_ERRNO | fault.error.unsigned_abs());
        program.push(load(NUMBER));
        match fault.argument {
            Some((index, value)) => program.extend([
                unless(number, 3),
                load(ARGUMENTS + 8 * index + LOW_HALF),
                unless(value, 1),
                error,
            ]),
            None => program.extend([unless(number, 1), error]),
        }
    }
    program.push(answer(libc::SECCOMP_RET_ALLOW));
    let filter = libc::sock_fprog {
        len: u16::try_from(program.len()).expect("a short program"),
        filter: program.as_mut_ptr(),
    };
    // SAFETY: `prctl` reads the filter, which outlives the call, and copies it.
    // Both calls change only what the calling thread may do.
    let installed = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &raw const filter,
            ) == 0
    };
    assert!(installed, "{}", std::io::Error::last_os_error());
}

/// Where the low half of a 64-bit argument lies.
const LOW_HALF: u32 = if cfg!(target_endian = "little") { 0 } else { 4 };

fn statement(code: u32, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code: u16::try_from(code).expect("an instruction has 16 bits"),
        jt: 0,
        jf: 0,
        k,
    }
}
