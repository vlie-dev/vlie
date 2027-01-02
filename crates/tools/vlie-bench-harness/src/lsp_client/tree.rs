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

/// How often [`Processes::end_tree`] looks for processes it hasn't seen yet, for each
/// signal: a tree that keeps growing can't hold the benchmark up.
const LOOKS: usize = 8;

/// What [`Processes::end_tree`] tells a process.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Suspend it, so it starts nothing more and keeps its parent.
    Stop,
    /// End it.
    Kill,
}

/// The machine's processes, as [`Processes::end_tree`] reads and signals them.
pub trait Processes {
    /// Every process running now.
    fn running(&mut self) -> Vec<Running>;

    /// Send `ending` to the process that has the number `pid` and started at
    /// `start`, and to no other that got the number since.
    fn signal(&mut self, pid: Pid, start: u64, ending: Ending);

    /// End `root`, which wasn't waited for yet, and every process it started,
    /// directly or not, except `own`, the caller's process.
    ///
    /// The tree is stopped before it is killed, because what a process started
    /// gets another parent as soon as it ends and can't be found from it any
    /// more. Each signal goes to a process that has the number and the start
    /// time it was found with. A process whose own parent had already exited
    /// isn't found, and Windows has no stop signal, so there one started between
    /// the look and the kill is found only while its parent's number is unused.
    fn end_tree(&mut self, root: Pid, own: Pid) {
        let mut tree = None;
        for ending in [Ending::Stop, Ending::Kill] {
            let mut everything = ending == Ending::Kill;
            for _ in 0..LOOKS {
                let running = self.running();
                let mut new = Vec::new();
                if tree.is_none() {
                    // It wasn't waited for, so its number is still its own.
                    let start = running.iter().find(|p| p.pid == root).map(|p| p.start);
                    new.extend(start.map(|_| root));
                    tree = start.map(|start| Tree::new(root, start));
                }
                let Some(tree) = &mut tree else {
                    break;
                };
                new.extend(tree.grow(&running));
                if new.is_empty() && !everything {
                    break;
                }
                for (pid, start) in tree.members() {
                    if (everything || new.contains(&pid)) && pid != own {
                        self.signal(pid, start, ending);
                    }
                }
                everything = false;
            }
        }
    }
}
