// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::io::Read as _;
use vlied_output::streams::{emit, set_stdout};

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
