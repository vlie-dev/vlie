// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state of an inference session, and how it incorporates bounds and
//! completes: everything the shared engine decides, under a scripted policy.

mod cancellation;
mod captures;
mod constraints;
mod cycles;
mod equalities;
mod fixation;
mod incorporation;
mod limits;
mod minimize;
mod modes;
mod pending;
mod policy_defaults;
mod reachability;
mod solving;
mod stuck;
mod variables;
