// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The finite check boundary used to test shared worker saturation.

use std::path::Path;
use std::sync::Arc;

use super::CallCancellation;

/// Hold every batch worker this check can admit until its test releases it.
pub(crate) fn saturate_batch(
    root: &Path,
    jobs: vlie_analysis::Jobs,
    cancellation: Option<&Arc<CallCancellation>>,
    on_warning: &mut impl FnMut(&str),
) {
    use vlie_common::scheduler::Scheduler;

    let release = root.join(".vlie-probe-release");
    let wait = || {
        while !release.is_file() && !cancellation.is_some_and(|call| call.is_cancelled()) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    if let Some((scheduler, _)) = Scheduler::current() {
        let permits = scheduler.batch_workers(jobs.threads().saturating_sub(1));
        let workers = permits.as_ref().map_or(0, |permits| permits.num_permits());
        let entered = Arc::new(std::sync::Barrier::new(workers + 1));
        let mut running = Vec::new();
        for _ in 0..workers {
            let entered = entered.clone();
            let release = release.clone();
            let cancellation = cancellation.cloned();
            running.push(
                scheduler.submit(vlie_common::scheduler::Lane::Batch, move || {
                    entered.wait();
                    while !release.is_file()
                        && !cancellation
                            .as_ref()
                            .is_some_and(|call| call.is_cancelled())
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }),
            );
        }
        entered.wait();
        on_warning("session batch saturated");
        wait();
        for worker in running {
            let _ = worker.blocking_recv();
        }
        drop(permits);
    } else {
        on_warning("session batch saturated");
        wait();
    }
    vlie_common::cancellation::checkpoint();
}
