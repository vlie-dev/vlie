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
pub(super) struct Process {
    pub(super) id: u32,
    parent: u32,
    /// Its process group, or 0 where there are none.
    group: u32,
    /// The Unix time of its start, in seconds.
    started: i64,
}

impl Process {
    const fn is(&self, other: &Self) -> bool {
        self.id == other.id && self.started.abs_diff(other.started) <= SAME_START.unsigned_abs()
    }
}

/// A command and every process that is known to come from it.
pub(super) struct Family {
    /// The command itself comes first.
    members: Vec<Process>,
}

impl Family {
    /// The family of a command that was started just now.
    pub(super) fn of(id: u32) -> Self {
        let command = Process {
            id,
            parent: 0,
            group: 0,
            started: Timestamp::now().as_second(),
        };
        Self {
            members: vec![command],
        }
    }

    /// Adds the new members among `all` processes of the system.
    pub(super) fn observe(&mut self, all: &[Process]) {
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
                let later = process.started + SAME_START >= member.started;
                if linked && later && !self.members.iter().any(|known| known.is(process)) {
                    self.members.push(*process);
                }
            }
        }
    }

    /// Ends every member that still runs, after the command itself has ended,
    /// and returns their ids.
    pub(super) fn end(&mut self, list: impl Fn() -> Result<Vec<Process>>) -> Result<Vec<u32>> {
        let deadline = Instant::now() + END_LIMIT;
        let mut ended = Vec::new();
        loop {
            let all = list()?;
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
                Instant::now() < deadline,
                "the processes {running:?} can't be ended"
            );
            for id in &running {
                if !ended.contains(id) {
                    ended.push(*id);
                }
            }
            kill(&running)?;
            thread::sleep(Duration::from_millis(100));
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
pub(super) fn list() -> Result<Vec<Process>> {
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

fn parse(text: &str) -> Result<Vec<Process>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    const fn process(id: u32, parent: u32, group: u32, started: i64) -> Process {
        Process {
            id,
            parent,
            group,
            started,
        }
    }

    fn family(id: u32, started: i64) -> Family {
        Family {
            members: vec![process(id, 0, 0, started)],
        }
    }

    fn ids(family: &Family) -> Vec<u32> {
        family.members.iter().map(|member| member.id).collect()
    }

    #[test]
    fn a_member_stays_known_after_its_parent_ended() {
        let mut family = family(10, 100);
        family.observe(&[
            process(12, 11, 12, 103),
            process(11, 10, 5, 101),
            process(10, 5, 5, 100),
            // One of the user, and the caller with its other children.
            process(40, 1, 40, 102),
            process(5, 1, 5, 50),
            process(6, 5, 5, 101),
        ]);
        assert_eq!(ids(&family), [10, 11, 12]);
        // The daemon has another parent now. It starts a worker, and a process
        // of its group whose own parent is gone.
        family.observe(&[
            process(12, 1, 12, 104),
            process(13, 12, 12, 110),
            process(14, 1, 12, 111),
        ]);
        assert_eq!(ids(&family), [10, 11, 12, 13, 14]);
    }

    #[test]
    fn a_reused_id_makes_no_relative() {
        // Windows names a parent that ended before the member got its id.
        let mut windows = family(10, 100);
        windows.observe(&[process(20, 10, 0, 40), process(10, 5, 0, 100)]);
        assert_eq!(ids(&windows), [10]);
        // The command ended, and another process has its id and children.
        let mut later = family(10, 100);
        later.observe(&[process(10, 1, 10, 500), process(21, 10, 10, 501)]);
        assert_eq!(ids(&later), [10]);
    }

    #[test]
    fn the_lists_of_both_systems_are_read() {
        let unix = "    1     0     1 Ss   Thu Jan  1 00:00:05 2026\n\
                    \x20  77     1    77 Z    Thu Dec 31 15:29:28 2026\n\
                    \x20 275     1    77 Sl+  Thu Dec 31 15:29:28 2026\n";
        assert_eq!(
            parse(unix).unwrap(),
            [
                process(1, 0, 1, 1_767_225_605),
                process(275, 1, 77, 1_798_730_968)
            ]
        );
        assert_eq!(
            parse("4 0 0 R 1798730968\r\n\r\n").unwrap(),
            [process(4, 0, 0, 1_798_730_968)]
        );
        assert!(parse("ps: illegal option").is_err());
    }

    #[test]
    fn this_process_is_in_the_list() {
        let own = std::process::id();
        assert!(list().unwrap().iter().any(|process| process.id == own));
    }
}
