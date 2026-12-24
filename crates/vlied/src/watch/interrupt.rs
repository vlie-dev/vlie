// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Catching Ctrl+C for `vlie check --watch`, so the watch ends cleanly and
//! exits `0`: `SIGINT` on Unix, the console's Ctrl+C and Ctrl+Break on
//! Windows.

#[cfg(unix)]
pub(super) use unix::Guard;
#[cfg(windows)]
pub(super) use windows::Guard;

#[cfg(unix)]
mod unix {
    use std::sync::atomic::{AtomicBool, Ordering};

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_sigint(_sig: libc::c_int) {
        // Async-signal-safe: only an atomic store on a static flag.
        INTERRUPTED.store(true, Ordering::SeqCst);
    }

    /// Catches `SIGINT` for the watch and restores the previous disposition
    /// on drop.
    pub(in crate::watch) struct Guard {
        previous: libc::sighandler_t,
    }

    impl Guard {
        pub(in crate::watch) fn install() -> std::io::Result<Self> {
            INTERRUPTED.store(false, Ordering::SeqCst);
            // SAFETY: `handle_sigint` is an `extern "C"` function that performs
            // only an async-signal-safe atomic store to `INTERRUPTED` and never
            // unwinds or accesses non-signal-safe state.
            let previous = unsafe {
                libc::signal(
                    libc::SIGINT,
                    handle_sigint as *const () as libc::sighandler_t,
                )
            };
            if previous == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { previous })
        }

        pub(in crate::watch) fn is_interrupted(&self) -> bool {
            INTERRUPTED.load(Ordering::SeqCst)
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: `self.previous` is the valid `sighandler_t` returned by
            // `libc::signal` in `Guard::install`, so restoring it is sound.
            unsafe {
                libc::signal(libc::SIGINT, self.previous);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    use windows_sys::core::BOOL;

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    /// Takes Ctrl+C and Ctrl+Break, which the console delivers on a thread
    /// of its own, as the end of the watch; any other event goes on to the
    /// next handler.
    unsafe extern "system" fn handle_ctrl(ctrl_type: u32) -> BOOL {
        match ctrl_type {
            CTRL_C_EVENT | CTRL_BREAK_EVENT => {
                INTERRUPTED.store(true, Ordering::SeqCst);
                1
            }
            _ => 0,
        }
    }

    /// Catches the console's Ctrl+C and Ctrl+Break for the watch and removes
    /// its handler on drop.
    pub(in crate::watch) struct Guard;

    impl Guard {
        pub(in crate::watch) fn install() -> std::io::Result<Self> {
            INTERRUPTED.store(false, Ordering::SeqCst);
            // SAFETY: `handle_ctrl` matches `PHANDLER_ROUTINE`, performs only
            // an atomic store to a static flag, and never unwinds.
            if unsafe { SetConsoleCtrlHandler(Some(handle_ctrl), 1) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self)
        }

        pub(in crate::watch) fn is_interrupted(&self) -> bool {
            // The client's report covers an interrupt that arrived while the
            // engine was starting.
            INTERRUPTED.load(Ordering::SeqCst) || vlie::handoff::client_interrupted()
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: removes the handler `install` added, by the same
            // function pointer.
            unsafe {
                SetConsoleCtrlHandler(Some(handle_ctrl), 0);
            }
        }
    }
}
