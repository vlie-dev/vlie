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
pub(crate) fn report(line: fmt::Arguments<'_>) {
    let _ = writeln!(vlie_lsp::logging::Stderr, "{line}");
}

/// Writes `output`, the command's result, to stdout and flushes it.
///
/// Returns the exit code of a failed run, `2`, once a failed write has been
/// reported.
pub(crate) fn emit(output: fmt::Arguments<'_>) -> Result<(), i32> {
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
pub(crate) fn set_stdout(writer: io::PipeWriter) -> StdoutScope {
    StdoutScope {
        previous: STDOUT.replace(Some(writer)),
        _thread: PhantomData,
    }
}

/// Restores the previous writer on the same thread that installed it.
pub(crate) struct StdoutScope {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn nested_stdout_scopes_restore_the_original_writer() {
        let (mut outer, outer_writer) = io::pipe().unwrap();
        let (mut inner, inner_writer) = io::pipe().unwrap();
        {
            let _outer = set_stdout(outer_writer);
            emit(format_args!("first\n")).unwrap();
            {
                let _inner = set_stdout(inner_writer);
                emit(format_args!("inner\n")).unwrap();
            }
            emit(format_args!("last\n")).unwrap();
        }
        let mut contents = String::new();
        outer.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "first\nlast\n");
        contents.clear();
        inner.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "inner\n");
    }

    #[test]
    fn concurrent_stdout_scopes_keep_their_own_writers() {
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for id in 0..4 {
                let barrier = &barrier;
                scope.spawn(move || {
                    let (mut reader, writer) = io::pipe().unwrap();
                    {
                        let _redirected = set_stdout(writer);
                        barrier.wait();
                        emit(format_args!("call {id}\n")).unwrap();
                    }
                    let mut output = String::new();
                    reader.read_to_string(&mut output).unwrap();
                    assert_eq!(output, format!("call {id}\n"));
                });
            }
        });
    }

    #[test]
    fn a_closed_stdout_pipe_returns_the_failed_run_code() {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let _scope = set_stdout(writer);
        assert_eq!(emit(format_args!("output")), Err(2));
    }
}
