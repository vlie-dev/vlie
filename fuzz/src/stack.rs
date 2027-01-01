// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running an input on the stack that production gives it.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;

struct Job {
    input: Vec<u8>,
    work: fn(&[u8]),
}

struct Worker {
    jobs: SyncSender<Job>,
    done: Receiver<()>,
}

/// Runs `work` on `input` on a thread with the stack of every thread that
/// runs analysis, which `VLIE_STACK_SIZE` sets.
///
/// libFuzzer calls a target on the main thread, whose 8 MiB overflow on input
/// that a user's machine reads, so an overflow here is one there. One thread
/// serves all inputs. A panic on it ends the process as one on the main
/// thread does, because `libfuzzer-sys` aborts in the panic hook, before
/// anything can catch the panic.
pub fn on_analysis_stack(input: &[u8], work: fn(&[u8])) {
    static WORKER: OnceLock<Mutex<Worker>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| Mutex::new(spawn()));
    let worker = worker.lock().unwrap_or_else(PoisonError::into_inner);
    let input = input.to_vec();
    worker
        .jobs
        .send(Job { input, work })
        .expect("the worker lives as long as the process");
    worker
        .done
        .recv()
        .expect("the worker lives as long as the process");
}

fn spawn() -> Worker {
    let (jobs, queue) = sync_channel::<Job>(0);
    let (finished, done) = sync_channel(0);
    thread::Builder::new()
        .name("vlie-fuzz".to_owned())
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || {
            while let Ok(Job { input, work }) = queue.recv() {
                work(&input);
                // The input goes before the target returns, so libFuzzer's
                // leak check doesn't count it.
                drop(input);
                if finished.send(()).is_err() {
                    break;
                }
            }
        })
        .expect("the system starts a thread");
    Worker { jobs, done }
}
