// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The processes that a command started, also those that outlive it.
//!
//! A Gradle daemon leaves the session of its client, and once the client has
//! ended nothing links the two. So the family is recorded while the command
//! runs, from the system's list of processes. A process belongs to it when a
//! member started it or leads its process group. An id can be given to another
//! process later, so a member is known by its id and its start.

use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use jiff::Timestamp;
use jiff::fmt::strtime;
use jiff::tz::TimeZone;

use crate::release::capture;

/// How far two reports of one start can differ, in seconds: `ps` computes it
/// from the uptime.
const SAME_START: i64 = 2;

/// How long the ended processes may take to disappear.
const END_LIMIT: Duration = Duration::from_secs(30);

/// Prints the id, parent, process group, state and start of each process.
const LIST_ON_WINDOWS: &str = "Get-CimInstance Win32_Process | Where-Object CreationDate | \
     ForEach-Object { '{0} {1} 0 R {2}' -f $_.ProcessId, $_.ParentProcessId, \
     ([DateTimeOffset]$_.CreationDate).ToUnixTimeSeconds() }";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    pub parent: u32,
    /// Its process group, or 0 where there are none.
    pub group: u32,
    /// The Unix time of its start, in seconds.
    pub started: i64,
}

impl Process {
    const fn is(&self, other: &Self) -> bool {
        self.id == other.id && self.started.abs_diff(other.started) <= SAME_START.unsigned_abs()
    }
}

/// Operating-system process and monotonic clock operations for cleanup.
pub trait Processes {
    /// A snapshot of the processes that still run.
    ///
    /// # Errors
    ///
    /// The process list cannot be read.
    fn snapshot(&mut self) -> Result<Vec<Process>>;

    /// Ends the specified processes. They may disappear before the operation.
    ///
    /// # Errors
    ///
    /// The termination operation cannot be started.
    fn kill(&mut self, ids: &[u32]) -> Result<()>;

    /// The current monotonic time.
    fn now(&self) -> Instant;

    /// Waits before polling processes again.
    fn sleep(&mut self, duration: Duration);
}

/// The process operations of a live preparation attempt.
pub(super) struct SystemProcesses<L> {
    list: L,
}

impl<L> SystemProcesses<L> {
    pub(super) const fn new(list: L) -> Self {
        Self { list }
    }
}

impl<L: Fn() -> Result<Vec<Process>>> Processes for SystemProcesses<L> {
    fn snapshot(&mut self) -> Result<Vec<Process>> {
        (self.list)()
    }

    fn kill(&mut self, ids: &[u32]) -> Result<()> {
        kill(ids)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

/// A command and every process that is known to come from it.
pub struct Family {
    /// The command itself comes first.
    members: Vec<Process>,
}

impl Family {
    /// The family of a command that was started just now.
    pub fn of(id: u32) -> Self {
        let command = Process {
            id,
            parent: 0,
            group: 0,
            started: Timestamp::now().as_second(),
        };
        Self::from_process(command)
    }

    /// Tracks a command from a process snapshot.
    pub fn from_process(command: Process) -> Self {
        Self {
            members: vec![command],
        }
    }

    /// All observed members of the command family, including exited parents.
    pub fn members(&self) -> &[Process] {
        &self.members
    }

    /// Adds the new members among `all` processes of the system.
    pub fn observe(&mut self, all: &[Process]) {
        // Another process has the id of a member that ended.
        let replaced = |member: &Process| {
            all.iter()
                .any(|process| process.id == member.id && !process.is(member))
        };
        let mut next = 0;
        while let Some(&member) = self.members.get(next) {
            next += 1;
            if replaced(&member) {
                continue;
            }
            for process in all {
                let linked = process.parent == member.id || process.group == member.id;
                // Windows keeps the id of a parent that ended long ago, which
                // the member can have now.
                let later = process.started.saturating_add(SAME_START) >= member.started;
                if linked && later && !self.members.iter().any(|known| known.is(process)) {
                    self.members.push(*process);
                }
            }
        }
    }

    /// Ends every member that still runs, after the command itself has ended,
    /// and returns their ids.
    ///
    /// # Errors
    ///
    /// The process list or termination operation fails, or family members
    /// remain running when the cleanup deadline expires.
    pub fn end(&mut self, system: &mut impl Processes) -> Result<Vec<u32>> {
        let deadline = system.now() + END_LIMIT;
        let mut ended = Vec::new();
        loop {
            let all = system.snapshot()?;
            self.observe(&all);
            let running: Vec<u32> = all
                .iter()
                .filter(|process| self.members.iter().any(|member| member.is(process)))
                .map(|process| process.id)
                .collect();
            if running.is_empty() {
                return Ok(ended);
            }
            ensure!(
                system.now() < deadline,
                "the processes {running:?} can't be ended"
            );
            for id in &running {
                if !ended.contains(id) {
                    ended.push(*id);
                }
            }
            system.kill(&running)?;
            system.sleep(Duration::from_millis(100));
        }
    }
}

/// Ends the processes. One of them can have ended by itself, which makes the
/// command fail, so the next list decides.
fn kill(ids: &[u32]) -> Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.arg("/F");
        for id in ids {
            command.args(["/PID", &id.to_string()]);
        }
        command
    } else {
        let mut command = Command::new("kill");
        command.arg("-KILL").args(ids.iter().map(u32::to_string));
        command
    };
    command.output().context("ending processes")?;
    Ok(())
}

/// Every process of the system that still runs.
pub fn list() -> Result<Vec<Process>> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", LIST_ON_WINDOWS]);
        command
    } else {
        let mut command = Command::new("ps");
        command.args(["-axo", "pid=,ppid=,pgid=,stat=,lstart="]);
        command.env("LC_ALL", "C").env("TZ", "UTC0");
        command
    };
    parse(&capture(&mut command).context("listing the processes")?)
}

pub fn parse(text: &str) -> Result<Vec<Process>> {
    let mut found = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let process = parse_line(line).with_context(|| format!("not a process: {line}"))?;
        found.extend(process);
    }
    Ok(found)
}

/// The process of a line, or `None` for one that has ended and only waits for
/// its parent to read its status.
fn parse_line(line: &str) -> Result<Option<Process>> {
    let mut fields = line.split_whitespace();
    let mut next = || fields.next().context("a field is missing");
    let (id, parent, group) = (next()?.parse()?, next()?.parse()?, next()?.parse()?);
    let state = next()?;
    let start = fields.collect::<Vec<_>>().join(" ");
    let started = match start.parse() {
        Ok(seconds) => seconds,
        Err(_) => TimeZone::UTC
            .to_timestamp(strtime::parse("%a %b %d %H:%M:%S %Y", &start)?.to_datetime()?)?
            .as_second(),
    };
    Ok((!state.starts_with('Z')).then_some(Process {
        id,
        parent,
        group,
        started,
    }))
}
