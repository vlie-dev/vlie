// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The store across processes: a writer killed mid-transaction, two
//! writers at once, a process whose peer grows the map, and a peer that holds
//! the write lock or dies holding it (REQ-9898, REQ-9899, REQ-8250,
//! REQ-8634, REQ-8635).
//!
//! Each test re-executes this test binary as a child running one of the
//! `child_*` entry points, selected by environment variables. An entry point
//! returns at once when its variable is unset, so in a normal run it is an
//! empty test.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use vlie_store::{Store, Table};

/// Keys the writer cycles through.
const KEYS: u32 = 4_000;
/// Puts per write transaction.
const BATCH: u32 = 64;

const MODE: &str = "VLIE_STORE_TEST_MODE";
const DIR: &str = "VLIE_STORE_TEST_DIR";
const FIRST: &str = "VLIE_STORE_TEST_FIRST";

/// The value stored under `key`: the key itself and a hash of it, so a value
/// filed under the wrong key is detected.
fn value_for(key: u32) -> (u32, u64) {
    (key, xxhash(key))
}

fn xxhash(key: u32) -> u64 {
    // A cheap, fixed mix; the test needs determinism, not quality.
    let mut x = u64::from(key) ^ 0x9E37_79B9_7F4A_7C15;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn child(mode: &str, dir: &Path, first: u32) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    let entry = match mode {
        "unrelated" => "child_unrelated_mapping",
        "truncate" => "child_truncate",
        "verify" => "child_verify",
        "peer" | "retained_peer" => "child_peer",
        "hold" => "child_holder",
        "open" => "child_open",
        "reader" => "child_reader",
        "retention_gate" => "child_retention_gate",
        "contend" => "child_contend",
        _ => "child_write",
    };
    command
        .args([entry, "--exact", "--nocapture", "--test-threads", "1"])
        .env(MODE, mode)
        .env(DIR, dir)
        .env(FIRST, first.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Writes batches forever (`loop`), or the keys from `FIRST` once
/// (`once`), then exits.
#[test]
fn child_write() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let dir = std::env::var(DIR).unwrap();
    let first: u32 = std::env::var(FIRST).unwrap().parse().unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    let mut next = first;
    let mut written = 0;
    loop {
        store
            .write(|w| {
                for i in 0..BATCH {
                    let key = (next + i) % KEYS;
                    w.put(Table::ItemTree, &key.to_be_bytes(), &value_for(key))?;
                }
                Ok(())
            })
            .unwrap();
        next = (next + BATCH) % KEYS;
        written += BATCH;
        // Two writers starting half the key space apart cover all of it.
        if mode == "once" && written >= KEYS / 2 {
            return;
        }
    }
}

/// Opens the store and checks every key holds nothing or its own value.
#[test]
fn child_verify() {
    if std::env::var(MODE).is_err() {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    for key in 0..KEYS {
        if let Some(value) = store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()) {
            assert_eq!(value, value_for(key), "key {key} holds another key's value");
        }
    }
    assert!(!store.is_corrupt(), "a committed value failed its checksum");
}

/// REQ-9898, REQ-8250: killing a writer at any point, 1,000 times, never
/// leaves a store that fails to open or returns a value for the wrong key.
#[test]
fn a_killed_writer_never_corrupts_the_store() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let runs: u32 = std::env::var("VLIE_STORE_CRASH_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1_000);
    let dir = tempfile::tempdir().unwrap();
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    for run in 0..runs {
        let mut writer = child("loop", dir.path(), (run * BATCH) % KEYS)
            .spawn()
            .unwrap();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        std::thread::sleep(Duration::from_micros(2_000 + seed % 20_000));
        writer.kill().unwrap();
        writer.wait().unwrap();

        let verified = child("verify", dir.path(), 0).status().unwrap();
        assert!(
            verified.success(),
            "run {run}: the store failed verification"
        );
    }
}

/// REQ-9899: two processes writing at once both commit every write.
#[test]
fn two_writers_at_once_both_commit() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut a = child("once", dir.path(), 0).spawn().unwrap();
    let mut b = child("once", dir.path(), KEYS / 2).spawn().unwrap();
    assert!(a.wait().unwrap().success());
    assert!(b.wait().unwrap().success());

    let store = Store::shared(dir.path()).unwrap();
    for key in 0..KEYS {
        assert_eq!(
            store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()),
            Some(value_for(key)),
            "key {key} is missing"
        );
    }
}

/// Bytes of one large value, so a handful of them outgrow a small map.
const BIG: usize = 256 * 1024;
/// The map every peer opens with: 1 MiB, so a few large values grow it.
const SMALL_MAP: usize = 1 << 20;

/// The large value stored under `key`.
fn big_value(key: u32) -> Vec<u8> {
    vec![(key % 251) as u8 + 1; BIG]
}

/// Whether the store holds `key`'s large value, read through `get_with` and
/// through `present_masks`.
fn holds(store: &Store, key: u32) -> bool {
    let want = big_value(key);
    let read = store.get_with(Table::Stubs, &key.to_be_bytes(), |payload| payload == want);
    let masks = store.present_masks(&[key.to_be_bytes().to_vec()], &[Table::Stubs]);
    read == Some(true) && masks == [Table::Stubs.bit()]
}

/// A peer process driven line by line over stdin: each command runs against
/// a shared store opened with a 1 MiB map, and the peer answers `ok` on
/// stdout when it has run, so the parent orders the peers without a sleep.
///
/// Commands: `write <first> <count>` puts `count` large values from `first`,
/// and `read <first> <count>` fails unless every one reads back.
#[test]
fn child_peer() {
    let mode = std::env::var(MODE);
    if !matches!(mode.as_deref(), Ok("peer" | "retained_peer")) {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let store = if mode.as_deref() == Ok("retained_peer") {
        Store::shared_retained(Path::new(&dir)).unwrap()
    } else {
        Store::shared_with_map_size_for_test(Path::new(&dir), SMALL_MAP).unwrap()
    };
    println!("ok");
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split(' ');
        let command = words.next().unwrap();
        let first: u32 = words.next().unwrap().parse().unwrap();
        let count: u32 = words.next().unwrap().parse().unwrap();
        match command {
            "write" => {
                for key in first..first + count {
                    store
                        .write(|w| w.put_raw(Table::Stubs, &key.to_be_bytes(), &big_value(key)))
                        .unwrap();
                }
            }
            "read" => {
                for key in first..first + count {
                    assert!(holds(&store, key), "key {key} reads as a miss");
                }
            }
            other => panic!("unknown command {other}"),
        }
        println!("ok");
    }
}

/// One peer process and the pipes the parent drives it through.
struct Peer {
    process: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Peer {
    fn spawn(dir: &Path) -> Peer {
        Self::spawn_mode(dir, "peer")
    }

    fn spawn_mode(dir: &Path, mode: &str) -> Peer {
        let mut command = child(mode, dir, 0);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut process = command.spawn().unwrap();
        let stdin = process.stdin.take().unwrap();
        let stdout = BufReader::new(process.stdout.take().unwrap());
        let mut peer = Peer {
            process,
            stdin,
            stdout,
        };
        peer.expect_ok("open");
        peer
    }

    /// The test harness may print its own lines before the peer's `ok`, so
    /// skip to the next `ok`; end of output means the peer died.
    fn expect_ok(&mut self, what: &str) {
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(read > 0, "the peer failed during `{what}`");
            if line.trim_end().ends_with("ok") {
                return;
            }
        }
    }

    fn run(&mut self, command: &str) {
        writeln!(self.stdin, "{command}").unwrap();
        self.stdin.flush().unwrap();
        self.expect_ok(command);
    }

    fn finish(self) {
        let Peer {
            mut process, stdin, ..
        } = self;
        drop(stdin);
        assert!(process.wait().unwrap().success());
    }
}

/// REQ-9899: a process keeps reading and writing correct values after a peer
/// grows the map past the size this process mapped, with both still open.
#[test]
fn a_process_adopts_the_map_size_another_process_grew() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut a = Peer::spawn(dir.path());
    a.run("write 0 1");
    let mut b = Peer::spawn(dir.path());

    // B grows the map past 1 MiB, then A reads through its stale map.
    b.run("write 100 6");
    a.run("read 0 1");
    a.run("read 100 6");

    // B grows it again, and A's next transaction is a write.
    b.run("write 200 12");
    a.run("write 1 1");
    a.run("read 0 2");
    a.run("read 100 6");
    a.run("read 200 12");

    // B sees A's write, and A sees B's write after that.
    b.run("read 1 1");
    b.run("write 300 1");
    a.run("read 300 1");

    a.finish();
    b.finish();

    let store = Store::shared(dir.path()).unwrap();
    for key in [0, 1, 100, 105, 200, 211, 300] {
        assert!(holds(&store, key), "key {key} is missing");
    }
}

#[cfg(unix)]
#[test]
fn child_unrelated_mapping() {
    if std::env::var(MODE).as_deref() != Ok("unrelated") {
        return;
    }
    use std::os::fd::AsRawFd;

    extern "C" fn previous(_: libc::c_int) {
        // SAFETY: _exit is async-signal-safe and terminates only this subprocess.
        unsafe { libc::_exit(42) }
    }
    // SAFETY: this child installs the handler before opening its only store.
    unsafe { libc::signal(libc::SIGBUS, previous as *const () as libc::sighandler_t) };
    let dir = std::env::var_os(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store.write(|w| w.put(Table::Stubs, b"key", &1u32)).unwrap();
    let empty = tempfile::tempfile().unwrap();
    store.get_with(Table::Stubs, b"key", |_| {
        // SAFETY: the read is within this child's read-only mapping. The
        // backing file is empty so the kernel delivers SIGBUS to the handler.
        unsafe {
            let page = libc::mmap(
                std::ptr::null_mut(),
                4096,
                libc::PROT_READ,
                libc::MAP_SHARED,
                empty.as_raw_fd(),
                0,
            );
            assert_ne!(page, libc::MAP_FAILED);
            page.cast::<u8>().read_volatile();
        }
    });
    panic!("a fault outside the store did not reach the previous handler");
}

#[cfg(unix)]
#[test]
fn a_fault_in_an_unrelated_mapping_chains_to_the_previous_handler() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("unrelated", dir.path(), 0)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
}

#[cfg(unix)]
#[test]
fn child_truncate() {
    if std::env::var(MODE).as_deref() != Ok("truncate") {
        return;
    }
    let dir = std::env::var_os(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store
        .write(|w| w.put(Table::Stubs, b"key", &42u32))
        .unwrap();
    let data = std::fs::OpenOptions::new()
        .write(true)
        .open(store.path().join("data.mdb"))
        .unwrap();
    let mode = std::env::var(FIRST).unwrap();
    if mode == "2" {
        // Every page of the value is touched only after the file lost it,
        // so each touch faults inside the read.
        store
            .write(|w| w.put_raw(Table::Stubs, b"big", &big_value(7)))
            .unwrap();
        let value = store.get_with(Table::Stubs, b"big", |bytes| {
            data.set_len(0).unwrap();
            bytes.iter().map(|&b| u64::from(b)).sum::<u64>()
        });
        assert_eq!(value, None);
    } else if mode == "3" {
        // Truncate from another thread while this one reads in a loop, so
        // faults land wherever LMDB happens to be, B-tree pages included.
        store
            .write(|w| {
                for key in 0..KEYS {
                    w.put(Table::Stubs, &key.to_be_bytes(), &value_for(key))?;
                }
                Ok(())
            })
            .unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(20));
                data.set_len(0).unwrap();
            });
            let keys: Vec<Vec<u8>> = (0..KEYS).map(|k| k.to_be_bytes().to_vec()).collect();
            while !store.is_corrupt() {
                for key in 0..KEYS {
                    if let Some(value) = store.get::<(u32, u64)>(Table::Stubs, &key.to_be_bytes()) {
                        assert_eq!(value, value_for(key));
                    }
                }
                store.present_masks(&keys, &[Table::Stubs]);
            }
        });
    } else if mode == "1" {
        // The reader's own last committed page remains readable, but the
        // latest root page belongs to a peer and is now beyond EOF.
        let len = data.metadata().unwrap().len();
        let mut writer = Peer::spawn(Path::new(&dir));
        writer.run("write 100 6");
        writer.finish();
        assert!(data.metadata().unwrap().len() > len);
        data.set_len(len).unwrap();
        assert_eq!(
            store.present_masks(&[100u32.to_be_bytes().to_vec()], &[Table::Stubs]),
            [0]
        );
    } else {
        data.set_len(0).unwrap();
    }
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), None);
    assert!(store.is_corrupt());
    assert!(store.path().join("corrupt").exists());
    assert!(store.write(|w| w.put(Table::Stubs, b"key", &1u32)).is_err());
}

/// REQ-8632: pages lost after the read passed its extent check fault inside
/// the read, which the process survives, discards and quarantines.
#[cfg(unix)]
#[test]
fn truncation_during_a_read_discards_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 2)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
    assert!(
        Store::shared(dir.path())
            .unwrap()
            .get::<u32>(Table::Stubs, b"key")
            .is_none()
    );
}

/// REQ-8632: a truncation racing reads in another thread never kills the
/// process, whatever page LMDB was reading.
#[cfg(unix)]
#[test]
fn truncation_racing_reads_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 3)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

#[cfg(unix)]
#[test]
fn presence_scan_survives_truncation_of_a_peers_commit() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 1)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

/// A damaged header can prevent LMDB itself from opening the environment.
#[test]
fn a_truncated_header_is_marked_for_recovery_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let format = dir
        .path()
        .join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    std::fs::create_dir(&format).unwrap();
    std::fs::write(format.join("data.mdb"), [0]).unwrap();
    assert!(Store::shared(dir.path()).is_err());
    assert!(format.join("corrupt").exists());
    let store = Store::shared(dir.path()).unwrap();
    assert!(!format.join("corrupt").exists());
    assert!(!store.is_corrupt());
}

/// Intact metadata with a missing committed page must leave no live
/// environment behind when the same process reopens the store.
#[cfg(unix)]
#[test]
fn a_truncated_commit_is_rebuilt_in_the_process_that_detected_it() {
    let dir = tempfile::tempdir().unwrap();
    assert!(child("once", dir.path(), 0).status().unwrap().success());
    let format = dir
        .path()
        .join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let data = std::fs::OpenOptions::new()
        .write(true)
        .open(format.join("data.mdb"))
        .unwrap();
    data.set_len(data.metadata().unwrap().len() - 1).unwrap();
    drop(data);
    assert!(matches!(
        Store::shared(dir.path()),
        Err(vlie_store::StoreError::Corrupt { table: "data.mdb" })
    ));
    assert!(format.join("corrupt").exists());
    let store = Store::shared(dir.path()).unwrap();
    assert_eq!(
        store.get::<(u32, u64)>(Table::ItemTree, &0u32.to_be_bytes()),
        None
    );
    store
        .write(|w| w.put(Table::ItemTree, b"key", &1u32))
        .unwrap();
    assert_eq!(store.get::<u32>(Table::ItemTree, b"key"), Some(1));
}

#[cfg(unix)]
#[test]
fn truncated_mapping_is_quarantined_then_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        child("truncate", dir.path(), 0)
            .stderr(Stdio::inherit())
            .status()
            .unwrap()
            .success()
    );
    let format = dir
        .path()
        .join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let peer = std::fs::File::open(format.join("recovery.lock")).unwrap();
    peer.try_lock_shared().unwrap();
    assert!(Store::shared(dir.path()).is_err());
    assert!(format.join("corrupt").exists());
    drop(peer);
    let store = Store::shared(dir.path()).unwrap();
    assert!(!store.is_corrupt());
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), None);
    store
        .write(|w| w.put(Table::Stubs, b"key", &43u32))
        .unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), Some(43));
}

/// How long a write waits for a peer's write lock before it runs read-only.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// Holds the write lock, inside one write transaction, until killed, and
/// tells its parent when it does.
#[test]
fn child_holder() {
    if std::env::var(MODE).as_deref() != Ok("hold") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store
        .write(|w| {
            w.put(Table::ItemTree, &KEYS.to_be_bytes(), &value_for(KEYS))?;
            println!("held");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(120));
            Ok(())
        })
        .unwrap();
}

/// Start a process that holds the write lock, once it does.
fn holder(dir: &Path) -> std::process::Child {
    let mut command = child("hold", dir, 0);
    let mut holder = command.stdout(Stdio::piped()).spawn().unwrap();
    // The test harness prints its own lines before the child's.
    let held = BufReader::new(holder.stdout.as_mut().unwrap())
        .lines()
        .map_while(Result::ok)
        .any(|line| line.contains("held"));
    assert!(held, "the holder never took the write lock");
    holder
}

/// REQ-8634: a write that can't take the write lock a peer holds within two
/// seconds fails and leaves the instance read-only. Reads go on, later
/// writes fail at once instead of waiting again, and a write that finds the
/// lock free ends the mode.
#[test]
fn a_writer_that_waits_two_seconds_runs_read_only() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    let key = 7_u32;
    store
        .write(|w| w.put(Table::ItemTree, &key.to_be_bytes(), &value_for(key)))
        .unwrap();
    let mut holder = holder(dir.path());

    let started = std::time::Instant::now();
    let refused = store
        .write(|w| w.put(Table::ItemTree, &1_u32.to_be_bytes(), &value_for(1)))
        .unwrap_err();
    let waited = started.elapsed();
    assert!(
        waited >= LOCK_WAIT && waited < LOCK_WAIT * 4,
        "the write waited {waited:?}"
    );
    let vlie_store::StoreError::ReadOnly { holder: named } = refused else {
        panic!("expected a read-only refusal, got {refused:?}");
    };
    assert_eq!(named, holder.id().to_string());
    assert!(store.is_read_only());

    // Reads work, and a second write fails at once.
    assert_eq!(
        store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()),
        Some(value_for(key))
    );
    let started = std::time::Instant::now();
    assert!(
        store
            .write(|w| w.put(Table::ItemTree, &2_u32.to_be_bytes(), &value_for(2)))
            .is_err()
    );
    assert!(started.elapsed() < LOCK_WAIT / 2);

    // The holder leaves, and the next write takes the lock.
    holder.kill().unwrap();
    holder.wait().unwrap();
    store
        .write(|w| w.put(Table::ItemTree, &3_u32.to_be_bytes(), &value_for(3)))
        .unwrap();
    assert!(!store.is_read_only());
    assert_eq!(
        store.get::<(u32, u64)>(Table::ItemTree, &3_u32.to_be_bytes()),
        Some(value_for(3))
    );
}

/// REQ-8635: the process that recorded itself in the lock file died, so its
/// lock is stale: a write takes it at once, without waiting out the two
/// seconds and without running read-only, and the killed transaction's
/// writes never reached the store.
#[test]
fn the_lock_of_a_dead_process_is_taken_at_once() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut holder = holder(dir.path());
    holder.kill().unwrap();
    holder.wait().unwrap();

    let store = Store::shared(dir.path()).unwrap();
    let started = std::time::Instant::now();
    store
        .write(|w| w.put(Table::ItemTree, &5_u32.to_be_bytes(), &value_for(5)))
        .unwrap();
    assert!(started.elapsed() < LOCK_WAIT, "{:?}", started.elapsed());
    assert!(!store.is_read_only());
    assert_eq!(
        store.get::<(u32, u64)>(Table::ItemTree, &KEYS.to_be_bytes()),
        None
    );
    let recorded = std::fs::read_to_string(store.path().join("writer.lock")).unwrap();
    assert_eq!(recorded, std::process::id().to_string());
}

/// Print `line` for the parent, behind the marker that tells it from the
/// test harness's own text, which can precede it on the same line.
fn report(line: &str) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "RESULT {line}").unwrap();
    out.flush().unwrap();
}

/// The next line a child reported.
fn reported(lines: &mut impl Iterator<Item = String>) -> String {
    lines
        .find_map(|line| {
            line.split_once("RESULT ")
                .map(|(_, result)| result.to_owned())
        })
        .expect("the child exited without reporting")
}

/// Opens the store while a peer holds the write lock, reports how long that
/// took and whether the store is read-only and serves a read, then waits for
/// its parent and writes.
#[test]
fn child_open() {
    if std::env::var(MODE).as_deref() != Ok("open") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let started = std::time::Instant::now();
    let store = Store::shared(Path::new(&dir)).unwrap();
    let opened = started.elapsed();
    let read = store.get::<(u32, u64)>(Table::ItemTree, &7_u32.to_be_bytes());
    report(&format!(
        "opened {} read_only={} read={} stale={}",
        opened.as_millis(),
        store.is_read_only(),
        read == Some(value_for(7)),
        store.stale_readers_cleared()
    ));
    let mut go = String::new();
    std::io::stdin().read_line(&mut go).unwrap();
    store
        .write(|w| w.put(Table::ItemTree, &9_u32.to_be_bytes(), &value_for(9)))
        .unwrap();
    report(&format!("wrote read_only={}", store.is_read_only()));
}

/// REQ-8634: a process that opens a store in the current format while a peer
/// holds the write lock opens within the bound, read-only, serves reads, and
/// writes once the holder has died.
#[test]
fn a_process_opening_under_contention_opens_read_only() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    {
        let store = Store::shared(dir.path()).unwrap();
        store
            .write(|w| w.put(Table::ItemTree, &7_u32.to_be_bytes(), &value_for(7)))
            .unwrap();
    }
    let mut holder = holder(dir.path());
    let mut opener = child("open", dir.path(), 0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(opener.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok);
    let opened = reported(&mut lines);
    let fields: Vec<&str> = opened.split_whitespace().collect();
    let millis: u64 = fields[1].parse().unwrap();
    assert!(
        Duration::from_millis(millis) < LOCK_WAIT * 4,
        "the open took {millis} ms"
    );
    assert_eq!(&fields[2..4], ["read_only=true", "read=true"], "{opened}");

    holder.kill().unwrap();
    holder.wait().unwrap();
    writeln!(opener.stdin.take().unwrap()).unwrap();
    assert_eq!(reported(&mut lines), "wrote read_only=false");
    assert!(opener.wait().unwrap().success());
}

/// Holds a read transaction until killed, and tells its parent when it does.
#[test]
fn child_reader() {
    if std::env::var(MODE).as_deref() != Ok("reader") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store
        .write(|w| w.put(Table::ItemTree, &7_u32.to_be_bytes(), &value_for(7)))
        .unwrap();
    store.get_with(Table::ItemTree, &7_u32.to_be_bytes(), |_| {
        report("reading");
        std::thread::sleep(Duration::from_secs(120));
    });
}

/// Opening a store clears the reader slot of a process killed while it read,
/// which would otherwise keep LMDB from reusing the pages that reader saw.
/// LMDB starts the reader table over when the opener is the only process
/// with the store open, so a peer keeps it open meanwhile.
#[test]
fn opening_clears_the_reader_slot_of_a_killed_process() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let peer = Store::shared(dir.path()).unwrap();
    assert_eq!(peer.stale_readers_cleared(), 0);
    let mut reader = child("reader", dir.path(), 0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(reader.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok);
    assert_eq!(reported(&mut lines), "reading");
    reader.kill().unwrap();
    reader.wait().unwrap();

    let mut opener = child("open", dir.path(), 0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(opener.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok);
    let opened = reported(&mut lines);
    assert!(opened.ends_with("stale=1"), "{opened}");
    writeln!(opener.stdin.take().unwrap()).unwrap();
    assert!(opener.wait().unwrap().success());
}

/// Writes large transactions back to back for a few seconds and fails on
/// the first write that errs.
#[test]
fn child_contend() {
    if std::env::var(MODE).as_deref() != Ok("contend") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let first: u32 = std::env::var(FIRST).unwrap().parse().unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(4);
    let mut writes = 0_u32;
    while std::time::Instant::now() < until {
        store
            .write(|w| {
                for i in 0..4 {
                    w.put(Table::ItemTree, &(first + i).to_be_bytes(), &big_value(i))?;
                }
                Ok(())
            })
            .unwrap();
        writes += 1;
    }
    report(&format!("writes={writes}"));
}

/// REQ-8634, REQ-9899: two processes writing back to back for seconds share
/// the lock fairly, so neither waits out the bound and no write fails.
#[test]
fn two_busy_writers_never_starve_each_other() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let spawn = |first| {
        child("contend", dir.path(), first)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (mut a, mut b) = (spawn(0), spawn(100));
    for peer in [&mut a, &mut b] {
        let mut lines = BufReader::new(peer.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok);
        let writes = reported(&mut lines);
        assert!(writes.starts_with("writes="), "{writes}");
        assert!(peer.wait().unwrap().success());
    }
}

/// REQ-8306: a live peer remains usable while older salted stores are pruned.
#[test]
fn retention_preserves_an_open_store() {
    let root = tempfile::tempdir().unwrap();
    let path = |salt: u64| root.path().join(format!("0123456789abcdef-{salt:016x}"));
    let mut peer = Peer::spawn_mode(&path(0), "retained_peer");
    peer.run("write 1 1");
    let mut second = Peer::spawn_mode(&path(0), "retained_peer");
    second.run("read 1 1");
    second.finish();
    for salt in 1..4 {
        Peer::spawn_mode(&path(salt), "retained_peer").finish();
    }
    // Reopen the second oldest store so the next opening prunes the actual
    // least recently opened unused store, not merely the lowest salt.
    Peer::spawn_mode(&path(1), "retained_peer").finish();
    let _current = Store::shared_retained(&path(4)).unwrap();
    assert!(path(0).exists());
    assert!(!path(2).exists());
    assert!(path(1).exists());
    peer.run("read 1 1");
    peer.run("write 2 1");
    peer.finish();
    let _next = Store::shared_retained(&path(5)).unwrap();
    assert!(!path(0).exists());
    assert!(path(4).exists());
}

/// Holds the retention gate long enough to exercise the timeout. The child
/// releases it even when a regression makes the parent wait without a bound.
#[test]
fn child_retention_gate() {
    if std::env::var(MODE).as_deref() != Ok("retention_gate") {
        return;
    }
    let path = std::env::var_os(DIR).unwrap();
    let gate = std::fs::File::create(path).unwrap();
    gate.lock().unwrap();
    report("held");
    std::thread::sleep(LOCK_WAIT * 4);
}

/// A stalled retention peer cannot block a workspace open indefinitely.
#[test]
fn retention_gate_wait_is_bounded() {
    let root = tempfile::tempdir().unwrap();
    let gate = root.path().join("0123456789abcdef.lock");
    let path = root.path().join("0123456789abcdef-0000000000000001");
    let mut peer = child("retention_gate", &gate, 0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(peer.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok);
    assert_eq!(reported(&mut lines), "held");
    let started = std::time::Instant::now();
    let result = Store::shared_retained(&path);
    let elapsed = started.elapsed();
    let _ = peer.kill();
    peer.wait().unwrap();
    assert!(
        matches!(result, Err(vlie_store::StoreError::Io(error)) if error.kind() == std::io::ErrorKind::TimedOut)
    );
    assert!(
        elapsed >= LOCK_WAIT && elapsed < LOCK_WAIT * 4,
        "{elapsed:?}"
    );
    assert!(Store::shared_retained(&path).is_ok());
}

#[test]
fn legacy_cleanup_preserves_a_live_peer_then_removes_the_store() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join(".vlie/cache/index");
    let mut peer = Peer::spawn(&legacy);
    peer.run("write 1 1");
    Store::remove_legacy_workspace_store(root.path());
    assert!(legacy.exists());
    peer.run("read 1 1");
    peer.run("write 2 1");
    peer.finish();
    Store::remove_legacy_workspace_store(root.path());
    assert!(!legacy.exists());
}

#[test]
fn legacy_cleanup_preserves_unrecognized_content() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join(".vlie/cache/index");
    let valid = legacy.join("format-1");
    let unrelated = legacy.join("format-2");
    let other = legacy.join("precious");
    std::fs::create_dir_all(&unrelated).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(unrelated.join("notes"), "keep").unwrap();
    std::fs::write(other.join("file"), "keep").unwrap();
    Peer::spawn(&legacy).finish();
    let notes = valid.join("notes");
    std::fs::write(&notes, "keep this too").unwrap();
    Store::remove_legacy_workspace_store(root.path());
    assert!(valid.join("data.mdb").exists());
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "keep this too");
    std::fs::remove_file(notes).unwrap();
    Store::remove_legacy_workspace_store(root.path());
    assert!(!valid.exists());
    assert_eq!(
        std::fs::read_to_string(unrelated.join("notes")).unwrap(),
        "keep"
    );
    assert_eq!(std::fs::read_to_string(other.join("file")).unwrap(), "keep");
}

#[cfg(unix)]
#[test]
fn legacy_cleanup_refuses_redirected_ancestors() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let legacy = outside.path().join("cache/index");
    Peer::spawn(&legacy).finish();
    let data = legacy.join("format-1/data.mdb");
    let before = std::fs::read(&data).unwrap();
    let project_meta = root.path().join(".vlie");
    std::os::unix::fs::symlink(outside.path(), &project_meta).unwrap();
    Store::remove_legacy_workspace_store(root.path());
    assert_eq!(std::fs::read(&data).unwrap(), before);
    std::fs::remove_file(&project_meta).unwrap();
    std::fs::create_dir(&project_meta).unwrap();
    std::os::unix::fs::symlink(outside.path().join("cache"), project_meta.join("cache")).unwrap();
    Store::remove_legacy_workspace_store(root.path());
    assert_eq!(std::fs::read(&data).unwrap(), before);
}
