// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver call constraints, convention receiver types, and extension receiver compatibility.

/// Finds the typed receiver for iteration and other language convention calls.
pub mod convention_receiver_types;
/// Checks if the candidate extension receiver accepts the actual receiver type.
pub mod extension_receiver_match;
/// Constructs receiver constraints and propagates postponed type bindings.
pub mod receiver_call_constraints;
