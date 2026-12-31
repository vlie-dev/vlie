// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The processes a server started, found from the parent each one names.

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// One process of the machine, as a [`Tree`] reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Running {
    pub pid: Pid,
    pub parent: Option<Pid>,
    /// When it started, which tells it from an earlier process that had the
    /// same number.
    pub start: u64,
}

/// A process and everything it started, each with its start time.
///
/// A process stays in the tree once it was seen there, so it is still found
/// after its parent has exited and it has a new one. A process whose parent
/// exited before any look at the machine isn't in the tree: nothing says
/// any more who started it.
#[derive(Debug)]
pub(crate) struct Tree {
    members: BTreeMap<Pid, u64>,
}

impl Tree {
    /// The tree of `root`, which started at `start`, before any look for
    /// what it started.
    pub(crate) fn new(root: Pid, start: u64) -> Self {
        Self {
            members: BTreeMap::from([(root, start)]),
        }
    }

    /// Every process that was seen in the tree, with its start time.
    pub(crate) fn members(&self) -> impl Iterator<Item = (Pid, u64)> {
        self.members.iter().map(|(pid, start)| (*pid, *start))
    }

    /// Take in every process of `running` that a member still running
    /// started, directly or not, and return the new ones.
    pub(crate) fn grow(&mut self, running: &[Running]) -> Vec<Pid> {
        let mut children: FxHashMap<Pid, Vec<&Running>> = FxHashMap::default();
        for process in running {
            if let Some(parent) = process.parent {
                children.entry(parent).or_default().push(process);
            }
        }
        let mut queue: Vec<Pid> = running
            .iter()
            .filter(|p| self.members.get(&p.pid) == Some(&p.start))
            .map(|p| p.pid)
            .collect();
        let mut new = Vec::new();
        while let Some(pid) = queue.pop() {
            for child in children.get(&pid).into_iter().flatten() {
                if self.members.insert(child.pid, child.start) != Some(child.start) {
                    new.push(child.pid);
                    queue.push(child.pid);
                }
            }
        }
        new
    }
}

/// Read the machine's processes again, and what `kind` asks of each. Linux
/// lists a process's threads beside it, each with the memory of the whole
/// process, so they are left out.
pub(crate) fn refresh(system: &mut System, kind: ProcessRefreshKind) -> Vec<Running> {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind.without_tasks());
    system
        .processes()
        .iter()
        .map(|(pid, process)| Running {
            pid: *pid,
            parent: process.parent(),
            start: process.start_time(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(pid: u32, parent: u32, start: u64) -> Running {
        Running {
            pid: Pid::from_u32(pid),
            parent: Some(Pid::from_u32(parent)),
            start,
        }
    }

    fn pids(mut pids: Vec<Pid>) -> Vec<u32> {
        pids.sort();
        pids.into_iter().map(Pid::as_u32).collect()
    }

    #[test]
    fn a_tree_holds_what_its_root_started_and_nothing_beside_it() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        let machine = [
            running(1, 0, 0),
            running(10, 1, 5),
            running(12, 11, 7),
            running(11, 10, 6),
            running(20, 1, 6),
        ];
        assert_eq!(pids(tree.grow(&machine)), [11, 12]);
        assert!(tree.grow(&machine).is_empty());
    }

    /// Its parent has exited, so another process is its parent now.
    #[test]
    fn a_member_with_a_new_parent_stays_and_so_does_what_it_starts() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        tree.grow(&[running(10, 1, 5), running(11, 10, 6), running(12, 11, 7)]);
        let later = [running(10, 1, 5), running(12, 1, 7), running(13, 12, 8)];
        assert_eq!(pids(tree.grow(&later)), [13]);
    }

    /// The number of a member that exited can go to a process that has
    /// nothing to do with the tree.
    #[test]
    fn a_process_that_reuses_a_members_number_starts_nothing_in_the_tree() {
        let mut tree = Tree::new(Pid::from_u32(10), 5);
        tree.grow(&[running(10, 1, 5), running(11, 10, 6)]);
        let later = [running(10, 1, 5), running(11, 1, 90), running(12, 11, 91)];
        assert!(tree.grow(&later).is_empty());
        assert!(tree.members().any(|m| m == (Pid::from_u32(11), 6)));
    }
}
