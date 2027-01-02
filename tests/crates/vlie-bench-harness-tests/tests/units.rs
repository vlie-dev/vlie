// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure unit tests of the benchmark harness decisions: no process, socket or
//! compiler runs.

use vlie_test_support as _;

#[path = "units/answers.rs"]
mod answers;
#[path = "units/attach.rs"]
mod attach;
#[path = "units/client.rs"]
mod client;
#[path = "units/compare.rs"]
mod compare;
#[path = "units/completion.rs"]
mod completion;
#[path = "units/figures.rs"]
mod figures;
#[path = "units/framing.rs"]
mod framing;
#[path = "units/install.rs"]
mod install;
#[path = "units/judge.rs"]
mod judge;
#[path = "units/pipe.rs"]
mod pipe;
#[path = "units/processes.rs"]
mod processes;
#[path = "units/record.rs"]
mod record;
#[path = "units/servers.rs"]
mod servers;
#[path = "units/soak.rs"]
mod soak;

#[path = "units/worktree_pair.rs"]
mod worktree_pair;
