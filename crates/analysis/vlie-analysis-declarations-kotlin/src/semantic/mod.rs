// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin declaration semantic checks.

pub mod delegation;
pub mod generics;
pub mod modifiers;
pub mod operators;
pub mod receivers;
pub mod redeclaration;
pub mod redundant;
pub mod resolution;
pub mod resolution_labels;
pub mod type_parameters;
pub mod visibility;

/// A Kotlin constructor or type parameter has one successor in its
/// declaration's chain. Constructor errors include the path to the
/// cycle, while an upper bound is cyclic only on the cycle itself.
#[derive(Clone, Copy)]
pub enum CyclePolicy {
    /// Mark only nodes in the cycle.
    Members,
    /// Mark the cycle and all nodes whose successor chain enters it.
    IncludePaths,
}

/// Mark nodes in the successor graph that meet `policy`.
///
/// # Panics
/// Panics if a successor index is outside `edges`.
pub fn cyclic_nodes(edges: &[Option<usize>], policy: CyclePolicy) -> Vec<bool> {
    #[derive(Clone, Copy)]
    enum State {
        New,
        Active(usize),
        Done,
    }

    let mut states = vec![State::New; edges.len()];
    let mut cyclic = vec![false; edges.len()];
    let mut path = Vec::new();
    for start in 0..edges.len() {
        let mut current = Some(start);
        while let Some(index) = current {
            match states[index] {
                State::New => {
                    #[cfg(feature = "test-utils")]
                    CHAIN_VISITS.set(CHAIN_VISITS.get() + 1);
                    states[index] = State::Active(path.len());
                    path.push(index);
                    current = edges[index];
                }
                State::Active(at) => {
                    for &member in &path[at..] {
                        cyclic[member] = true;
                    }
                    break;
                }
                State::Done => break,
            }
        }
        let enters_cycle = matches!(policy, CyclePolicy::IncludePaths)
            && current.is_some_and(|index| cyclic[index]);
        for index in path.drain(..) {
            states[index] = State::Done;
            cyclic[index] |= enters_cycle;
        }
    }
    cyclic
}

#[cfg(feature = "test-utils")]
thread_local! {
    /// Per-thread work counter for the instrumented analysis.
    pub static CHAIN_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
