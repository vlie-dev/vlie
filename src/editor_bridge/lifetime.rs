// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watches the editor independently of any daemon call.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

/// REQ-9959 bounds exit even when the live server is stalled.
const EDITOR_EXIT_BOUND: Duration = Duration::from_secs(5);

/// Independent lifetime signals also observed while connecting or draining output.
pub struct Signals {
    dead: watch::Sender<bool>,
    /// When the input reader encountered the end of the editor stream.
    pub(super) closed: watch::Sender<Option<Instant>>,
    /// Whether a replacement daemon is still being established.
    pub(super) recovering: watch::Sender<bool>,
    /// Whether the editor has requested a normal exit.
    pub(super) exiting: watch::Sender<bool>,
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}

impl Signals {
    /// Create signals that initially describe a live editor.
    pub fn new() -> Self {
        Self {
            dead: watch::channel(false).0,
            closed: watch::channel(None).0,
            recovering: watch::channel(false).0,
            exiting: watch::channel(false).0,
        }
    }

    /// Open a process handle once, so PID reuse cannot mask editor death.
    pub(super) fn monitor(&self, pid: i32) {
        let dead = self.dead.clone();
        match waitpid_any::WaitHandle::open(pid) {
            Ok(mut handle) => {
                std::thread::spawn(move || {
                    if handle.wait().is_ok() {
                        dead.send_replace(true);
                    }
                });
            }
            #[cfg(unix)]
            Err(error) if error.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error()) => {
                dead.send_replace(true);
            }
            Err(_) => {}
        }
    }

    /// End the bridge independently of a stalled daemon or output writer.
    pub async fn editor_gone(&self) {
        let mut dead = self.dead.subscribe();
        let mut closed = self.closed.subscribe();
        let mut recovering = self.recovering.subscribe();
        let mut exiting = self.exiting.subscribe();
        loop {
            let dead_now = *dead.borrow_and_update();
            let closed_at = *closed.borrow_and_update();
            let recovering_now = *recovering.borrow_and_update();
            let exiting_now = *exiting.borrow_and_update();
            if (dead_now && !exiting_now) || (closed_at.is_some() && recovering_now) {
                return;
            }
            let deadline = closed_at
                .filter(|_| !exiting_now)
                .map(|closed| closed + EDITOR_EXIT_BOUND);
            tokio::select! {
                () = super::until(deadline), if deadline.is_some() => return,
                _ = dead.changed() => {},
                _ = closed.changed() => {},
                _ = recovering.changed() => {},
                _ = exiting.changed() => {},
            }
        }
    }
}
