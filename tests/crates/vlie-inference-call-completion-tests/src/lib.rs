// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated call completion, candidate targeting and postponed callback tests.

#[cfg(test)]
use vlie_inference_call_snapshots as _;
#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod branches;
#[cfg(test)]
mod completion;
#[cfg(test)]
mod dispatch;
#[cfg(test)]
mod receiver_applicability;
#[cfg(test)]
mod setup;
#[cfg(test)]
mod suspension;
#[cfg(test)]
mod targets;
