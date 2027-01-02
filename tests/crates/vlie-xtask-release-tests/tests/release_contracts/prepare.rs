// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::atomic::AtomicU32;

    use anyhow::bail;
    use std::{
        process::{Command, Stdio},
        sync::atomic::Ordering,
        time::Duration,
    };
    use vlie_xtask_release::pgo::family::list;
    use vlie_xtask_release::pgo::prepare::*;

    #[test]
    fn a_project_gets_three_attempts_and_every_failure_is_named() {
        let names = ["a", "b", "c", "d"];
        for jobs in [0, 1, 2, 8] {
            let calls = [const { AtomicU32::new(0) }; 4];
            let failed = each(&names, jobs, Duration::ZERO, |name| {
                let index = names.iter().position(|known| *known == name).unwrap();
                let call = calls[index].fetch_add(1, Ordering::Relaxed) + 1;
                match name {
                    "a" => Ok(()),
                    "b" if call == 3 => Ok(()),
                    _ => bail!("refused"),
                }
            });
            assert_eq!(failed.unwrap(), ["c", "d"], "{jobs} jobs");
            assert_eq!(calls.map(AtomicU32::into_inner), [1, 3, 3, 3]);
        }
    }

    /// The release of 0.0.5 stopped at this: a Gradle process of the first try
    /// held the lock of the project in each later one.
    #[cfg(unix)]
    #[test]
    fn a_process_that_a_failed_try_left_does_not_hold_up_the_next_one() {
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let [lock, seen] = ["lock", "seen"].map(|name| dir.path().join(name));
        // A user's process that names the project too.
        let mut other = Command::new("sleep").arg("300").spawn().unwrap();
        // The second try fails as long as the holder of the lock runs. The
        // first one ends once its holder was in a list.
        let script =
            "if [ -e lock ]; then kill -0 \"$(cat lock)\" 2>/dev/null && exit 1; exit 0; fi
            sleep 300 & echo $! > lock.new; mv lock.new lock
            while [ ! -e seen ]; do sleep 0.05; done; exit 1";
        let holder = || fs::read_to_string(&lock).ok()?.trim().parse::<u32>().ok();
        let failed = each(&["hoplite"], 1, Duration::ZERO, |name| {
            let mut command = Command::new("sh");
            command.args(["-c", script]).current_dir(dir.path());
            command.stdin(Stdio::null());
            attempt(name, &mut command, Duration::from_millis(20), || {
                let all = list()?;
                if all.iter().any(|process| Some(process.id) == holder()) {
                    fs::write(&seen, "")?;
                }
                Ok(all)
            })
        });
        let others_run = other.try_wait().unwrap().is_none();
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(failed.unwrap().is_empty(), "the lock is still held");
        assert!(seen.exists());
        assert!(others_run, "a process of someone else was ended");
    }

    #[test]
    fn a_worker_that_panics_fails_the_preparation() {
        let result = each(&["a", "b"], 1, Duration::ZERO, |_| panic!("a defect"));
        assert!(result.is_err());
    }
}

#[test]
fn a_preparation_observes_and_ends_only_its_failed_family() {
    use anyhow::Result;
    use std::time::{Duration, Instant};
    use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
    use vlie_xtask_release::pgo::{
        family::{Family, Process, Processes},
        prepare::attempt_with,
    };

    struct System {
        now: Instant,
        snapshots: ScriptedCalls<(), Result<Vec<Process>>>,
        killed: Vec<Vec<u32>>,
    }
    impl Processes for System {
        fn snapshot(&mut self) -> Result<Vec<Process>> {
            self.snapshots.call(()).unwrap()
        }
        fn kill(&mut self, ids: &[u32]) -> Result<()> {
            self.killed.push(ids.to_owned());
            Ok(())
        }
        fn now(&self) -> Instant {
            self.now
        }
        fn sleep(&mut self, duration: Duration) {
            self.now += duration;
        }
    }
    let command = Process {
        id: 20,
        parent: 10,
        group: 10,
        started: 100,
    };
    let daemon = Process {
        id: 30,
        parent: 20,
        group: 30,
        started: 101,
    };
    let other = Process {
        id: 50,
        parent: 1,
        group: 50,
        started: 100,
    };
    let mut family = Family::from_process(command);
    let mut system = System {
        now: Instant::now(),
        snapshots: ScriptedCalls::new([
            Ok(vec![command, daemon, other]),
            Ok(vec![daemon, other]),
            Ok(vec![other]),
        ]),
        killed: Vec::new(),
    };
    let mut polls = ScriptedCalls::new([Ok(None), Ok(Some(exit_status(1)))]);
    let error = attempt_with(
        "demo",
        &mut family,
        &mut system,
        Duration::from_secs(2),
        || polls.call(()).unwrap(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("left the processes [30]"));
    assert_eq!(system.killed, [vec![30]]);
    let mut family = Family::from_process(command);
    let mut system = System {
        now: Instant::now(),
        snapshots: ScriptedCalls::new([Err(anyhow::anyhow!("list failed"))]),
        killed: Vec::new(),
    };
    assert!(
        attempt_with(
            "demo",
            &mut family,
            &mut system,
            Duration::from_secs(2),
            || Ok(Some(exit_status(0)))
        )
        .is_ok()
    );
    assert!(system.killed.is_empty());
    let mut system = System {
        now: Instant::now(),
        snapshots: ScriptedCalls::new([Ok(vec![command]), Err(anyhow::anyhow!("cleanup failed"))]),
        killed: Vec::new(),
    };
    assert!(
        attempt_with(
            "demo",
            &mut family,
            &mut system,
            Duration::from_secs(2),
            || Err(anyhow::anyhow!("poll failed"))
        )
        .unwrap_err()
        .to_string()
        .contains("poll failed")
    );
}
