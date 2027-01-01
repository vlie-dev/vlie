// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's writes to its standard streams, each of which may fail.

use std::cell::RefCell;
use std::fmt;
use std::io::{self, Write as _};
use std::marker::PhantomData;
use std::rc::Rc;

/// Writes a line of status, a warning or an error to stderr. A full or broken
/// stderr leaves nothing to report that to, and must not turn the run's exit
/// code into a panic's (`REQ-3227`).
pub fn report(line: fmt::Arguments<'_>) {
    let _ = writeln!(vlie_lsp_protocol::logging::Stderr, "{line}");
}

/// Writes `output`, the command's result, to stdout and flushes it.
///
/// Returns the exit code of a failed run, `2`, once a failed write has been
/// reported.
pub fn emit(output: fmt::Arguments<'_>) -> Result<(), i32> {
    STDOUT
        .with_borrow_mut(|writer| {
            if let Some(writer) = writer {
                writer.write_fmt(output).and_then(|()| writer.flush())
            } else {
                let mut stdout = io::stdout().lock();
                stdout.write_fmt(output).and_then(|()| stdout.flush())
            }
        })
        .map_err(|e| {
            report(format_args!("Error: could not write to stdout: {e}"));
            2
        })
}

thread_local! {
    static STDOUT: RefCell<Option<io::PipeWriter>> = const { RefCell::new(None) };
}

/// Redirect stdout while the shared worker serves this call.
pub fn set_stdout(writer: io::PipeWriter) -> StdoutScope {
    StdoutScope {
        previous: STDOUT.replace(Some(writer)),
        _thread: PhantomData,
    }
}

/// Restores the previous writer on the same thread that installed it.
pub struct StdoutScope {
    previous: Option<io::PipeWriter>,
    // The guard owns thread-local state and therefore cannot be sent to
    // or shared with another thread.
    _thread: PhantomData<Rc<()>>,
}

impl Drop for StdoutScope {
    fn drop(&mut self) {
        STDOUT.set(self.previous.take());
    }
}
