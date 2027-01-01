// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nesting of a file's syntax ranges.

use std::cmp::Reverse;

use rowan::TextRange;

/// Values by the source ranges they cover, which nest as syntax does. Built
/// once in O(n log n), it finds the innermost range around another in
/// O(log n) for each level.
pub(crate) struct RangeTree<T> {
    nodes: Vec<RangeNode<T>>,
    roots: Vec<usize>,
}

struct RangeNode<T> {
    range: TextRange,
    value: T,
    parent: Option<usize>,
    children: Vec<usize>,
}

impl<T> RangeTree<T> {
    /// Of two values with one range, the later is the inner.
    pub(crate) fn new(mut values: Vec<(TextRange, T)>) -> Self {
        values.sort_by_key(|(range, _)| (range.start(), Reverse(range.end())));
        let mut nodes: Vec<RangeNode<T>> = Vec::with_capacity(values.len());
        let mut roots: Vec<usize> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        for (range, value) in values {
            while let Some(&top) = open.last() {
                if nodes[top].range.contains_range(range) {
                    break;
                }
                open.pop();
            }
            let parent = open.last().copied();
            let index = nodes.len();
            nodes.push(RangeNode {
                range,
                value,
                parent,
                children: Vec::new(),
            });
            match parent {
                Some(parent) => nodes[parent].children.push(index),
                None => roots.push(index),
            }
            open.push(index);
        }
        Self { nodes, roots }
    }

    /// The values whose range contains `range`, innermost first.
    pub(crate) fn enclosing(&self, range: TextRange) -> impl Iterator<Item = &T> {
        let mut innermost = self.around(&self.roots, range);
        while let Some(child) =
            innermost.and_then(|index| self.around(&self.nodes[index].children, range))
        {
            innermost = Some(child);
        }
        std::iter::successors(innermost, |&index| self.nodes[index].parent)
            .map(|index| &self.nodes[index].value)
    }

    fn around(&self, siblings: &[usize], range: TextRange) -> Option<usize> {
        let after =
            siblings.partition_point(|&index| self.nodes[index].range.start() <= range.start());
        let candidate = *siblings.get(after.checked_sub(1)?)?;
        self.nodes[candidate]
            .range
            .contains_range(range)
            .then_some(candidate)
    }
}
