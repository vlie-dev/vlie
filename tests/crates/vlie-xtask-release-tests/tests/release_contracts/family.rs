// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::family::*;

    const fn process(id: u32, parent: u32, group: u32, started: i64) -> Process {
        Process {
            id,
            parent,
            group,
            started,
        }
    }

    fn family(id: u32, started: i64) -> Family {
        Family::from_process(process(id, 0, 0, started))
    }

    fn ids(family: &Family) -> Vec<u32> {
        family.members().iter().map(|member| member.id).collect()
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

#[test]
fn process_start_tolerance_does_not_overflow_at_timestamp_limit() {
    use vlie_xtask_release::pgo::family::{Family, Process};

    let leader = Process {
        id: 1,
        parent: 0,
        group: 0,
        started: i64::MAX - 2,
    };
    let child = Process {
        id: 2,
        parent: 1,
        group: 0,
        started: i64::MAX,
    };
    let mut family = Family::from_process(leader);
    family.observe(&[leader, child]);
    assert_eq!(family.members(), &[leader, child]);
}

#[test]
fn process_listing_refuses_incomplete_or_malformed_rows_and_skips_zombies() {
    use vlie_xtask_release::pgo::family::{Process, parse};

    assert_eq!(
        parse(" \n  2 1 1 Z 99\n3 1 1 R 123\n").unwrap(),
        [Process {
            id: 3,
            parent: 1,
            group: 1,
            started: 123
        }]
    );
    assert!(parse("\n \n").unwrap().is_empty());
    for row in ["1 2", "1 n 3 R 42", "1 2 3 R invalid", "1 2 3 R"] {
        assert!(parse(row).is_err(), "{row}");
    }
}

mod cleanup {
    use anyhow::Result;
    use std::time::{Duration, Instant};
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_release::pgo::family::{Family, Process, Processes};

    struct System {
        now: Instant,
        snapshots: ScriptedCalls<(), Result<Vec<Process>>>,
        kills: ScriptedCalls<Vec<u32>, Result<()>>,
        sleeps: Vec<Duration>,
    }

    impl System {
        fn new(
            snapshots: impl IntoIterator<Item = Result<Vec<Process>>>,
            kills: impl IntoIterator<Item = Result<()>>,
        ) -> Self {
            Self {
                now: Instant::now(),
                snapshots: ScriptedCalls::new(snapshots),
                kills: ScriptedCalls::new(kills),
                sleeps: Vec::new(),
            }
        }
    }

    impl Processes for System {
        fn snapshot(&mut self) -> Result<Vec<Process>> {
            self.snapshots.call(()).unwrap()
        }

        fn kill(&mut self, ids: &[u32]) -> Result<()> {
            self.kills.call(ids.to_vec()).unwrap()
        }

        fn now(&self) -> Instant {
            self.now
        }

        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
            self.now += duration;
        }
    }

    const fn process(id: u32, parent: u32, group: u32, started: i64) -> Process {
        Process {
            id,
            parent,
            group,
            started,
        }
    }

    #[test]
    fn cleanup_rechecks_descendants_and_never_ends_reused_or_unrelated_ids() {
        let leader = process(10, 5, 5, 100);
        let child = process(11, 10, 11, 101);
        let worker = process(12, 11, 11, 110);
        let stranger = process(21, 1, 21, 100);
        let reused = process(10, 1, 10, 400);
        let mut family = Family::from_process(leader);
        family.observe(&[leader, child]);
        let mut system = System::new(
            [
                Ok(vec![child, stranger, reused]),
                Ok(vec![child, worker, stranger, reused]),
                Ok(vec![stranger, reused]),
            ],
            [Ok(()), Ok(())],
        );
        let ended = family.end(&mut system).unwrap();
        assert_eq!(ended, [11, 12]);
        assert_eq!(system.kills.calls(), &[vec![11], vec![11, 12]]);
        assert_eq!(system.sleeps, [Duration::from_millis(100); 2]);
        assert_eq!(system.snapshots.calls().len(), 3);
    }

    #[test]
    fn cleanup_stops_when_the_process_operations_fail() {
        let leader = process(10, 5, 5, 100);
        let mut family = Family::from_process(leader);
        let mut system = System::new([Err(anyhow::anyhow!("list failed"))], []);
        assert_eq!(
            family.end(&mut system).unwrap_err().to_string(),
            "list failed"
        );
        assert!(system.kills.calls().is_empty());
        assert!(system.sleeps.is_empty());
        let mut system = System::new([Ok(vec![leader])], [Err(anyhow::anyhow!("kill failed"))]);
        assert_eq!(
            family.end(&mut system).unwrap_err().to_string(),
            "kill failed"
        );
        assert_eq!(system.kills.calls(), &[vec![10]]);
        assert!(system.sleeps.is_empty());
    }

    #[test]
    fn cleanup_deadline_exhaustion_never_issues_another_kill() {
        let leader = process(10, 5, 5, 100);
        let mut family = Family::from_process(leader);
        let mut system = System::new((0..301).map(|_| Ok(vec![leader])), (0..300).map(|_| Ok(())));
        let error = family.end(&mut system).unwrap_err().to_string();
        assert!(error.contains("the processes [10] can't be ended"));
        assert_eq!(system.kills.calls().len(), 300);
        assert_eq!(system.snapshots.calls().len(), 301);
        assert_eq!(system.sleeps, vec![Duration::from_millis(100); 300]);
    }
}
