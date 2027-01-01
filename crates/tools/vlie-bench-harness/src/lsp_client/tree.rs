// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The processes a server started, found from the parent each one names.

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// One process of the machine, as a [`Tree`] reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Running {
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
pub struct Tree {
    members: BTreeMap<Pid, u64>,
}

impl Tree {
    /// The tree of `root`, which started at `start`, before any look for
    /// what it started.
    pub fn new(root: Pid, start: u64) -> Self {
        Self {
            members: BTreeMap::from([(root, start)]),
        }
    }

    /// Every process that was seen in the tree, with its start time.
    pub fn members(&self) -> impl Iterator<Item = (Pid, u64)> {
        self.members.iter().map(|(pid, start)| (*pid, *start))
    }

    /// Take in every process of `running` that a member still running
    /// started, directly or not, and return the new ones.
    pub fn grow(&mut self, running: &[Running]) -> Vec<Pid> {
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
pub fn refresh(system: &mut System, kind: ProcessRefreshKind) -> Vec<Running> {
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
