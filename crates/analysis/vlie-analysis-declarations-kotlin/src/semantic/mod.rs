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

/// Mark the nodes `0..count` whose chain of successors enters a cycle, those
/// on the cycle included, in the graph where `successor` gives each node at
/// most one next node, as a Kotlin constructor delegates to at most one.
///
/// `successor` is asked once for each node, so the walk stays linear
/// however long the chains are and wherever they start.
///
/// # Panics
/// Panics if `successor` returns a node outside `0..count`.
pub fn cyclic_nodes(count: usize, mut successor: impl FnMut(usize) -> Option<usize>) -> Vec<bool> {
    #[derive(Clone, Copy)]
    enum State {
        New,
        Active,
        Done,
    }

    let mut states = vec![State::New; count];
    let mut cyclic = vec![false; count];
    let mut path = Vec::new();
    for start in 0..count {
        let mut current = Some(start);
        let enters_cycle = loop {
            let Some(index) = current else {
                break false;
            };
            match states[index] {
                State::New => {
                    states[index] = State::Active;
                    path.push(index);
                    current = successor(index);
                }
                State::Active => break true,
                State::Done => break cyclic[index],
            }
        };
        for index in path.drain(..) {
            states[index] = State::Done;
            cyclic[index] = enters_cycle;
        }
    }
    cyclic
}
