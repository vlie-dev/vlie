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

use vlie_store::{Checkout, FileReference, Store, Table, content_key, path_identity, path_key};

/// Keys the writer cycles through.
const KEYS: u32 = 4_000;
/// Puts per write transaction.
const BATCH: u32 = 64;

const MODE: &str = "VLIE_STORE_TEST_MODE";
const DIR: &str = "VLIE_STORE_TEST_DIR";
const FIRST: &str = "VLIE_STORE_TEST_FIRST";
/// The checkout directory a child opens the store for.
const CHECKOUT: &str = "VLIE_STORE_TEST_CHECKOUT";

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
        "retain" => "child_retain",
        "edit" => "child_edit",
        "version" => "child_version",
        _ => "child_write",
    };
    command
        .arg(format!("processes::{entry}"))
        .args(["--exact", "--nocapture", "--test-threads", "1"])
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
    let mut reported_refusal = false;
    loop {
        let result = store.write(|w| {
            for i in 0..BATCH {
                let key = (next + i) % KEYS;
                w.put(Table::ItemTree, &key.to_be_bytes(), &value_for(key))?;
            }
            Ok(())
        });
        // A finite workload must resume the same batch after a peer holds
        // the lock for the full wait (REQ-8634). The store's refusal is
        // temporary, and no keys have been committed by this attempt.
        if mode == "once" && matches!(&result, Err(vlie_store::StoreError::ReadOnly { .. })) {
            if !reported_refusal {
                report("read-only");
                reported_refusal = true;
            }
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        result.unwrap();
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

/// Simulate a build declaring its own table format before opening any values.
#[test]
fn child_version() {
    if std::env::var(MODE).as_deref() != Ok("version") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let version: u32 = std::env::var(FIRST).unwrap().parse().unwrap();
    let round: u32 = std::env::var("VLIE_STORE_TEST_ROUND")
        .unwrap()
        .parse()
        .unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store.use_table_version(Table::ItemTree, version).unwrap();
    assert_eq!(
        store.get::<(u32, u32)>(Table::ItemTree, b"shared"),
        round.checked_sub(1).map(|previous| (version, previous))
    );
    let other = if version == 1 { 2_u32 } else { 1_u32 };
    assert_eq!(
        store.get::<(u32, u32)>(Table::ItemTree, &other.to_be_bytes()),
        None
    );
    store
        .write(|writer| {
            writer.put(Table::ItemTree, b"shared", &(version, round))?;
            writer.put(Table::ItemTree, &version.to_be_bytes(), &(version, round))
        })
        .unwrap();
    assert!(!store.is_corrupt());
}

/// REQ-0772, REQ-1162: independent builds alternate writes in one
/// environment, including across a stale format metadata record.
#[test]
fn different_table_formats_preserve_each_others_entries() {
    let dir = tempfile::tempdir().unwrap();
    let run = |version, round: u32| {
        let status = child("version", dir.path(), version)
            .env("VLIE_STORE_TEST_ROUND", round.to_string())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .unwrap();
        assert!(status.success(), "version {version}, round {round}");
    };
    run(1, 0);
    run(2, 0);

    mark_format_stale(dir.path());

    for round in 1..=3 {
        run(1, round);
        run(2, round);
    }
}

/// Replace the advisory format record in a test-owned store whose child
/// processes have exited and whose environment the parent has never opened.
fn mark_format_stale(dir: &Path) {
    let format = dir.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    // SAFETY: the test owns this directory, and no other mapping is open.
    let env = unsafe {
        heed::EnvOpenOptions::new()
            .max_dbs(Table::ALL.len() as u32 + 1)
            .open(&format)
    }
    .unwrap();
    env.create_databases_and_commit(
        env.write_txn().unwrap(),
        |opener, txn| -> Result<_, heed::Error> {
            let meta = opener
                .database_options()
                .types::<heed::types::Bytes, heed::types::Bytes>()
                .name("meta")
                .create(txn)?;
            let stale = vlie_store::STORE_FORMAT_VERSION ^ 1;
            meta.put(txn, b"format", &stale.to_le_bytes())?;
            Ok(heed::CommitOrAbort::<_, ()>::Commit(()))
        },
    )
    .unwrap()
    .unwrap_commit();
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
    let store = Store::shared(dir.path()).unwrap();
    // Hold a real write transaction until both peers report the documented
    // read-only refusal. Releasing it lets the two finite writers compete
    // for the lock and finish without depending on the machine's scheduling.
    let (mut a, mut b) = store
        .write(|_| {
            let spawn = |first| {
                child("once", dir.path(), first)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::inherit())
                    .spawn()
                    .unwrap()
            };
            let (mut a, mut b) = (spawn(0), spawn(KEYS / 2));
            for writer in [&mut a, &mut b] {
                let mut lines = BufReader::new(writer.stdout.as_mut().unwrap())
                    .lines()
                    .map_while(Result::ok);
                assert_eq!(reported(&mut lines), "read-only");
            }
            Ok((a, b))
        })
        .unwrap();
    assert!(a.wait().unwrap().success());
    assert!(b.wait().unwrap().success());

    for key in 0..KEYS {
        assert_eq!(
            store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()),
            Some(value_for(key)),
            "key {key} is missing"
        );
    }
    // A fresh process can also open and verify the committed store.
    assert!(
        child("verify", dir.path(), 0)
            .stderr(Stdio::inherit())
            .status()
            .unwrap()
            .success()
    );
}

/// Bytes of one large value, so a handful of them outgrow a small map.
const BIG: usize = 256 * 1024;
/// The map every peer opens with: 1 MiB, so a few large values grow it.
const SMALL_MAP: usize = 1 << 20;

/// The stores of one repository group, under a cache directory.
const GROUP: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// Open the salted store `dir` for one checkout that exists: the cache
/// directory the group is in.
fn open_retained(dir: &Path) -> Result<std::sync::Arc<Store>, vlie_store::StoreError> {
    let cache = dir.parent().and_then(Path::parent).unwrap();
    Store::shared_retained(dir, &Checkout::new(cache))
}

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
        open_retained(Path::new(&dir)).unwrap()
    } else {
        Store::shared_with_map_size_for_test(Path::new(&dir), SMALL_MAP).unwrap()
    };
    println!("ok");
    let mut held_publisher: Option<vlie_store::PublisherLease> = None;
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
            "pub-begin" => {
                held_publisher = Some(store.publisher_lease().unwrap());
            }
            "pub-publish" => {
                let digest = [first as u8; 16];
                let publisher = held_publisher.take().expect("peer holds a publisher lease");
                let published = publisher
                    .publish(|w| {
                        let ok = w.archive_publishable(None, &digest)?;
                        if ok {
                            w.put(
                                Table::Stubs,
                                &vlie_store::archive_key(&digest, "p/Peer.class"),
                                &first,
                            )?;
                        }
                        Ok(ok)
                    })
                    .unwrap();
                assert_eq!(
                    published,
                    count != 0,
                    "unexpected publish outcome for digest byte {first}"
                );
            }
            "pub-drop" => {
                drop(held_publisher.take());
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

    extern "C" fn previous_bus(_: libc::c_int) {
        // SAFETY: _exit is async-signal-safe and terminates only this subprocess.
        unsafe { libc::_exit(42) }
    }
    extern "C" fn previous_segv(_: libc::c_int) {
        // SAFETY: as above. Distinct codes detect crossed handlers.
        unsafe { libc::_exit(43) }
    }
    // SAFETY: this child installs both handlers before opening its only store.
    unsafe {
        libc::signal(
            libc::SIGBUS,
            previous_bus as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGSEGV,
            previous_segv as *const () as libc::sighandler_t,
        );
    }
    let protection_fault = std::env::var(FIRST).unwrap() == "1";
    let dir = std::env::var_os(DIR).unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    store.write(|w| w.put(Table::Stubs, b"key", &1u32)).unwrap();
    let empty = tempfile::tempfile().unwrap();
    store.get_with(Table::Stubs, b"key", |_| {
        // SAFETY: the child deliberately faults within its own mapping.
        // The empty file raises SIGBUS. On Linux, PROT_NONE raises SIGSEGV
        // before the kernel consults the file.
        unsafe {
            let page = libc::mmap(
                std::ptr::null_mut(),
                4096,
                if protection_fault {
                    libc::PROT_NONE
                } else {
                    libc::PROT_READ
                },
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
    #[cfg(target_os = "linux")]
    {
        let status = child("unrelated", dir.path(), 1)
            .stderr(Stdio::inherit())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(43));
    }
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
    } else if mode == "4" {
        // Truncate while several threads are actively scanning LMDB's B-tree
        // in one read transaction each, maximizing the chance of faulting on a
        // page mid-traversal.
        const SCAN_KEYS: u32 = 512;
        const READERS: usize = 16;
        const ROUNDS: u64 = 48;
        let keys: Vec<Vec<u8>> = (0..SCAN_KEYS).map(|k| k.to_be_bytes().to_vec()).collect();
        for round in 0..ROUNDS {
            let round_dir = Path::new(&dir).join(format!("round-{round}"));
            let round_store = Store::shared_with_map_size_for_test(&round_dir, SMALL_MAP).unwrap();
            round_store
                .write(|w| {
                    for key in 0..SCAN_KEYS {
                        w.put(Table::Stubs, &key.to_be_bytes(), &value_for(key))?;
                    }
                    Ok(())
                })
                .unwrap();
            let round_data = std::fs::OpenOptions::new()
                .write(true)
                .open(round_store.path().join("data.mdb"))
                .unwrap();
            let ready = std::sync::Barrier::new(READERS + 1);
            std::thread::scope(|scope| {
                for _ in 0..READERS {
                    scope.spawn(|| {
                        round_store.present_masks(&keys, &[Table::Stubs]);
                        ready.wait();
                        while !round_store.is_corrupt() {
                            round_store.present_masks(&keys, &[Table::Stubs]);
                        }
                    });
                }
                scope.spawn(|| {
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(100 + (round % 10) * 100));
                    round_data.set_len(0).unwrap();
                });
            });
            assert!(round_store.is_corrupt());
            assert!(round_store.path().join("corrupt").exists());
        }
        data.set_len(0).unwrap();
    } else if mode == "5" {
        // Truncate while concurrent threads check `archives_registered`.
        const ARCHIVES: usize = 256;
        const READERS: usize = 8;
        const ROUNDS: u64 = 32;
        let archives: Vec<([u8; 16], [u8; 16])> = (0..ARCHIVES as u32)
            .map(|i| {
                let mut loc = [0u8; 16];
                loc[..4].copy_from_slice(&i.to_be_bytes());
                let mut content = [0u8; 16];
                content[..4].copy_from_slice(&(i ^ 0xA5A5_5A5A).to_be_bytes());
                (loc, content)
            })
            .collect();
        for round in 0..ROUNDS {
            let round_dir = Path::new(&dir).join(format!("archives-{round}"));
            let round_store = Store::shared_with_map_size_for_test(&round_dir, SMALL_MAP).unwrap();
            round_store.write(|w| w.update_archives(&archives)).unwrap();
            let round_data = std::fs::OpenOptions::new()
                .write(true)
                .open(round_store.path().join("data.mdb"))
                .unwrap();
            let ready = std::sync::Barrier::new(READERS + 1);
            std::thread::scope(|scope| {
                for _ in 0..READERS {
                    scope.spawn(|| {
                        assert!(round_store.archives_registered(&archives));
                        ready.wait();
                        while !round_store.is_corrupt() {
                            let _ = round_store.archives_registered(&archives);
                        }
                    });
                }
                scope.spawn(|| {
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(100 + (round % 8) * 100));
                    round_data.set_len(0).unwrap();
                });
            });
            assert!(round_store.is_corrupt());
            assert!(round_store.path().join("corrupt").exists());
        }
        data.set_len(0).unwrap();
    } else if mode == "6" {
        // Truncate while concurrent threads check `holds_all`.
        const FILES: usize = 256;
        const READERS: usize = 8;
        const ROUNDS: u64 = 32;
        let checkout = Checkout::new(Path::new(&dir));
        let files: Vec<FileReference> = (0..FILES as u32)
            .map(|i| {
                let mut identity = [0u8; 16];
                identity[..4].copy_from_slice(&i.to_be_bytes());
                let mut content = [0u8; 16];
                content[..4].copy_from_slice(&(i + 1).to_be_bytes());
                FileReference { identity, content }
            })
            .collect();
        for round in 0..ROUNDS {
            let round_dir = Path::new(&dir).join(format!("holds-{round}"));
            let round_store = Store::shared_with_map_size_for_test(&round_dir, SMALL_MAP).unwrap();
            round_store
                .write(|w| w.reference(&checkout, &files))
                .unwrap();
            let round_data = std::fs::OpenOptions::new()
                .write(true)
                .open(round_store.path().join("data.mdb"))
                .unwrap();
            let ready = std::sync::Barrier::new(READERS + 1);
            std::thread::scope(|scope| {
                for _ in 0..READERS {
                    scope.spawn(|| {
                        assert!(round_store.holds_all(&checkout, &files).unwrap());
                        ready.wait();
                        while !round_store.is_corrupt() {
                            let _ = round_store.holds_all(&checkout, &files);
                        }
                    });
                }
                scope.spawn(|| {
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(100 + (round % 8) * 100));
                    round_data.set_len(0).unwrap();
                });
            });
            assert!(round_store.is_corrupt());
            assert!(round_store.path().join("corrupt").exists());
        }
        data.set_len(0).unwrap();
    } else if mode == "7" {
        // Truncate while concurrent threads run the reclaim scan (prefix and
        // table iterators over `meta` and file-keyed tables).
        const FILES: usize = 256;
        const READERS: usize = 8;
        const ROUNDS: u64 = 32;
        let checkout = Checkout::new(Path::new(&dir));
        let files: Vec<FileReference> = (0..FILES as u32)
            .map(|i| {
                let mut identity = [0u8; 16];
                identity[..4].copy_from_slice(&i.to_be_bytes());
                let mut content = [0u8; 16];
                content[..4].copy_from_slice(&(i + 1).to_be_bytes());
                FileReference { identity, content }
            })
            .collect();
        for round in 0..ROUNDS {
            let round_dir = Path::new(&dir).join(format!("reclaim-{round}"));
            let round_store = Store::shared_with_map_size_for_test(&round_dir, SMALL_MAP).unwrap();
            round_store
                .write(|w| {
                    w.reference(&checkout, &files)?;
                    for file in &files {
                        w.put(Table::ItemTree, &content_key(&file.content, 1), &1u8)?;
                    }
                    Ok(())
                })
                .unwrap();
            let round_data = std::fs::OpenOptions::new()
                .write(true)
                .open(round_store.path().join("data.mdb"))
                .unwrap();
            let ready = std::sync::Barrier::new(READERS + 1);
            std::thread::scope(|scope| {
                for _ in 0..READERS {
                    scope.spawn(|| {
                        round_store
                            .scan_reclaim_for_test(Duration::from_secs(365 * 24 * 60 * 60))
                            .unwrap();
                        ready.wait();
                        while !round_store.is_corrupt() {
                            let _ = round_store
                                .scan_reclaim_for_test(Duration::from_secs(365 * 24 * 60 * 60));
                        }
                    });
                }
                scope.spawn(|| {
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(100 + (round % 8) * 100));
                    round_data.set_len(0).unwrap();
                });
            });
            assert!(round_store.is_corrupt());
            assert!(round_store.path().join("corrupt").exists());
        }
        data.set_len(0).unwrap();
    } else if mode == "8" {
        // Truncate inside a `get_with` callback while peer threads run
        // `present_masks`, ensuring callbacks never map zero pages over live
        // B-tree pages that concurrent LMDB reads traverse.
        const SCAN_KEYS: u32 = 512;
        const SCANNERS: usize = 4;
        const ROUNDS: u64 = 32;
        let keys: Vec<Vec<u8>> = (0..SCAN_KEYS).map(|k| k.to_be_bytes().to_vec()).collect();
        for round in 0..ROUNDS {
            let round_dir = Path::new(&dir).join(format!("mixed-{round}"));
            let round_store = Store::shared_with_map_size_for_test(&round_dir, SMALL_MAP).unwrap();
            round_store
                .write(|w| {
                    for key in 0..SCAN_KEYS {
                        w.put(Table::Stubs, &key.to_be_bytes(), &value_for(key))?;
                    }
                    Ok(())
                })
                .unwrap();
            let round_data = std::fs::OpenOptions::new()
                .write(true)
                .open(round_store.path().join("data.mdb"))
                .unwrap();
            let ready = std::sync::Barrier::new(SCANNERS + 1);
            std::thread::scope(|scope| {
                for _ in 0..SCANNERS {
                    scope.spawn(|| {
                        round_store.present_masks(&keys, &[Table::Stubs]);
                        ready.wait();
                        while !round_store.is_corrupt() {
                            round_store.present_masks(&keys, &[Table::Stubs]);
                        }
                    });
                }
                scope.spawn(|| {
                    ready.wait();
                    std::thread::sleep(Duration::from_micros(100 + (round % 8) * 100));
                    let key = (round as u32) % SCAN_KEYS;
                    let result = round_store.get_with(Table::Stubs, &key.to_be_bytes(), |bytes| {
                        round_data.set_len(0).unwrap();
                        bytes.iter().map(|&b| u64::from(b)).sum::<u64>()
                    });
                    assert_eq!(result, None);
                });
            });
            assert!(round_store.is_corrupt());
            assert!(round_store.path().join("corrupt").exists());
        }
        data.set_len(0).unwrap();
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

/// REQ-8632: truncating the data file while concurrent threads traverse
/// LMDB's B-tree never crashes the process with SIGSEGV or SIGABRT.
#[cfg(unix)]
#[test]
fn truncation_racing_btree_scans_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 4)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

/// REQ-8632: truncating the data file while concurrent threads query
/// `archives_registered` never crashes the process.
#[cfg(unix)]
#[test]
fn truncation_racing_archives_registered_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 5)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

/// REQ-8632: truncating the data file while concurrent threads query
/// `holds_all` never crashes the process.
#[cfg(unix)]
#[test]
fn truncation_racing_holds_all_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 6)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

/// REQ-8632: truncating the data file while concurrent threads run the reclaim
/// scan never crashes the process.
#[cfg(unix)]
#[test]
fn truncation_racing_reclaim_scan_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 7)
        .stderr(Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success(), "reader exited with {status}");
}

/// REQ-8632: truncating inside a `get_with` callback while concurrent threads
/// scan the B-tree via `present_masks` never crashes the process.
#[cfg(unix)]
#[test]
fn truncation_racing_callbacks_and_scans_never_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let status = child("truncate", dir.path(), 8)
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

/// REQ-8634: a process that opens a store with existing tables while a peer
/// holds the write lock opens within the bound, read-only, serves reads, and
/// writes once the holder releases the lock, regardless of format metadata.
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
    assert_open_under_contention(dir.path(), || {
        holder.kill().unwrap();
        holder.wait().unwrap();
    });
}

/// REQ-8634, REQ-0772: stale advisory metadata cannot prevent a read-only
/// open when the tables exist and a peer holds the write lock.
#[test]
fn a_process_opening_under_contention_opens_read_only_with_stale_metadata() {
    let dir = tempfile::tempdir().unwrap();
    // Initialize in a child so the parent can independently change metadata
    // without opening a second mapping in the same process.
    assert!(child("once", dir.path(), 0).status().unwrap().success());
    let format = dir
        .path()
        .join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let writer = std::fs::File::options()
        .read(true)
        .write(true)
        .open(format.join("writer.lock"))
        .unwrap();
    writer.try_lock().unwrap();
    mark_format_stale(dir.path());
    assert_open_under_contention(dir.path(), || writer.unlock().unwrap());
}

fn assert_open_under_contention(dir: &Path, release: impl FnOnce()) {
    let mut opener = child("open", dir, 0)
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

    release();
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

/// The key under which contending writers count their turns, past the keys
/// that [`child_write`] fills.
const TURNS: u32 = KEYS;

/// The most turns a peer takes while a writer waits. A fair lock gives it the
/// turn it is in and the few it can take between two polls of the turnstile.
const FAIR_TURNS: u64 = 8;

/// The count of turns in the payload stored under [`TURNS`].
fn turn_count(payload: &[u8]) -> u64 {
    u64::from_le_bytes(payload.try_into().unwrap())
}

/// Writes large transactions back to back for a few seconds and reports how
/// many it made and the most turns its peer took while one of them waited.
///
/// Every transaction counts its turn, so the wait is measured in the peer's
/// turns and not in time: a commit waits for the disk, which can take longer
/// than the bound on a loaded machine and then rightly refuses the write.
#[test]
fn child_contend() {
    if std::env::var(MODE).as_deref() != Ok("contend") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let first: u32 = std::env::var(FIRST).unwrap().parse().unwrap();
    let store = Store::shared(Path::new(&dir)).unwrap();
    let key = TURNS.to_be_bytes();
    let turns = || {
        store
            .get_with(Table::ItemTree, &key, turn_count)
            .unwrap_or(0)
    };
    let until = std::time::Instant::now() + Duration::from_secs(4);
    let (mut writes, mut passed) = (0_u32, 0);
    while writes == 0 || std::time::Instant::now() < until {
        // A read-only instance tries the lock once and doesn't queue for it.
        let queues = !store.is_read_only();
        let before = turns();
        let written = store.write(|w| {
            let mut turn = 0;
            w.update_raw(Table::ItemTree, &key, |stored| {
                turn = stored.map_or(0, turn_count);
                Ok((turn + 1).to_le_bytes().to_vec())
            })?;
            for i in 0..4 {
                w.put(Table::ItemTree, &(first + i).to_be_bytes(), &big_value(i))?;
            }
            Ok(turn)
        });
        let reached = match written {
            Ok(turn) => {
                writes += 1;
                turn
            }
            Err(vlie_store::StoreError::ReadOnly { .. }) => {
                let reached = turns();
                std::thread::sleep(Duration::from_millis(2));
                reached
            }
            Err(error) => panic!("{error}"),
        };
        if queues {
            passed = passed.max(reached - before);
        }
    }
    report(&format!("{writes} {passed}"));
}

/// REQ-8634, REQ-9899: two processes writing back to back for seconds share
/// the lock fairly, so neither takes it again and again while the other waits.
#[test]
fn two_busy_writers_never_starve_each_other() {
    if std::env::var(MODE).is_ok() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // The tables exist before the writers contend, so both can open the store
    // whatever a peer's commit takes.
    assert!(child("once", dir.path(), 0).status().unwrap().success());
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
        let result = reported(&mut lines);
        let passed: u64 = result.split_once(' ').unwrap().1.parse().unwrap();
        assert!(
            passed <= FAIR_TURNS,
            "a peer took {passed} turns while a writer waited ({result})"
        );
        assert!(peer.wait().unwrap().success());
    }
}

/// REQ-8306: a live peer remains usable while older salted stores are pruned.
#[test]
fn retention_preserves_an_open_store() {
    let root = tempfile::tempdir().unwrap();
    let path = |salt: u64| root.path().join(GROUP).join(format!("{salt:016x}"));
    let mut peer = Peer::spawn_mode(&path(0), "retained_peer");
    peer.run("write 1 1");
    let mut second = Peer::spawn_mode(&path(0), "retained_peer");
    second.run("read 1 1");
    second.finish();
    for salt in 1..4 {
        Peer::spawn_mode(&path(salt), "retained_peer").finish();
    }
    // Reopen the second oldest store so a later opening prunes the actual
    // least recently opened unused store, not merely the lowest salt.
    Peer::spawn_mode(&path(1), "retained_peer").finish();
    let left = || -> Vec<u64> { (0..=5).filter(|&salt| path(salt).exists()).collect() };
    let _current = open_retained(&path(4)).unwrap();
    assert_eq!(
        left(),
        [0, 1, 2, 3, 4],
        "the open store and the latest four"
    );
    peer.run("read 1 1");
    peer.run("write 2 1");
    peer.finish();
    let _next = open_retained(&path(5)).unwrap();
    assert_eq!(left(), [1, 3, 4, 5]);
}

/// REQ-6223: worktrees on different project models keep their own stores,
/// however many the others open, until the worktree is gone.
#[test]
fn a_checkout_never_evicts_the_recent_store_of_another() {
    let root = tempfile::tempdir().unwrap();
    let path = |salt: u64| root.path().join(GROUP).join(format!("{salt:016x}"));
    let linked = root.path().join("linked");
    std::fs::create_dir(&linked).unwrap();
    // A store this process holds open is never pruned, so peers open them.
    let open = |salt: u64, checkout: &Path| {
        let status = child("retain", &path(salt), 0)
            .env(CHECKOUT, checkout)
            .status()
            .unwrap();
        assert!(status.success());
    };
    open(0, &linked);
    for salt in 1..=6 {
        open(salt, root.path());
    }
    let left = |salts: std::ops::RangeInclusive<u64>| -> Vec<u64> {
        salts.filter(|&salt| path(salt).exists()).collect()
    };
    assert_eq!(left(0..=6), [0, 3, 4, 5, 6]);

    std::fs::remove_dir(&linked).unwrap();
    open(7, root.path());
    assert_eq!(
        left(0..=7),
        [4, 5, 6, 7],
        "a deleted worktree keeps no store"
    );
}

/// REQ-6223: what a checkout keeps depends on its own openings alone. Four
/// later ones of a sibling never push out its older stores, whether the
/// sibling is still there or gone, and reopening one of its four keeps the
/// other three.
#[test]
fn overlapping_histories_keep_each_live_checkouts_latest_stores() {
    let root = tempfile::tempdir().unwrap();
    let path = |salt: u64| root.path().join(GROUP).join(format!("{salt:016x}"));
    let [first, second] = ["first", "second"].map(|name| root.path().join(name));
    for checkout in [&first, &second] {
        std::fs::create_dir(checkout).unwrap();
    }
    let open = |salt: u64, checkout: &Path| {
        let status = child("retain", &path(salt), 0)
            .env(CHECKOUT, checkout)
            .status()
            .unwrap();
        assert!(status.success());
    };
    let left = || -> Vec<u64> { (0..=9).filter(|&salt| path(salt).exists()).collect() };
    for salt in 0..4 {
        open(salt, &first);
    }
    // The sibling shares one store and opens four of its own after it.
    for salt in 3..8 {
        open(salt, &second);
    }
    assert_eq!(left(), [0, 1, 2, 3, 4, 5, 6, 7]);
    open(3, &first);
    assert_eq!(left(), [0, 1, 2, 3, 4, 5, 6, 7]);

    std::fs::remove_dir(&second).unwrap();
    open(3, &first);
    assert_eq!(left(), [0, 1, 2, 3], "the sibling's stores go with it");
    open(8, &first);
    assert_eq!(left(), [1, 2, 3, 8]);
}

/// Opens the salted store for the checkout the environment names.
#[test]
fn child_retain() {
    if std::env::var(MODE).as_deref() != Ok("retain") {
        return;
    }
    let dir = std::env::var_os(DIR).unwrap();
    let checkout = std::env::var_os(CHECKOUT).unwrap();
    Store::shared_retained(Path::new(&dir), &Checkout::new(Path::new(&checkout))).unwrap();
}

/// The text a file holds in a checkout, as its hash, and what a store entry
/// of it holds.
fn edited_file(path: &str, content: u8) -> FileReference {
    FileReference {
        identity: path_identity(None, path),
        content: [content; 16],
    }
}

/// The worktree of a peer edits a shared file, writes the entries of the new
/// text, and reclaims with no grace period.
#[test]
fn child_edit() {
    if std::env::var(MODE).as_deref() != Ok("edit") {
        return;
    }
    let dir = std::env::var(DIR).unwrap();
    let checkout = Checkout::new(Path::new(&std::env::var_os(CHECKOUT).unwrap()));
    let store = Store::shared(Path::new(&dir)).unwrap();
    let (old, new) = (edited_file("A.java", 1), edited_file("A.java", 2));
    store.reference_exactly(&checkout, &[old]).unwrap();
    store
        .write(|w| {
            w.reference(&checkout, &[new])?;
            w.put(Table::ItemTree, &content_key(&new.content, 1), &2u8)?;
            w.put(Table::Symbols, &path_key(&new.identity, &new.content), &2u8)
        })
        .unwrap();
    store.reclaim(Duration::ZERO).unwrap();
}

/// REQ-6223, REQ-8304: an edit in one worktree, and the reclaim after it,
/// never change what another worktree's process reads for its own text.
#[test]
fn an_edit_in_one_worktree_leaves_the_others_entries() {
    let dir = tempfile::tempdir().unwrap();
    let (main, linked) = (dir.path().join("main"), dir.path().join("linked"));
    for root in [&main, &linked] {
        std::fs::create_dir(root).unwrap();
    }
    let store = Store::shared(dir.path()).unwrap();
    let held = edited_file("A.java", 1);
    store
        .write(|w| {
            w.reference(&Checkout::new(&main), &[held])?;
            w.put(Table::ItemTree, &content_key(&held.content, 1), &1u8)?;
            w.put(
                Table::Symbols,
                &path_key(&held.identity, &held.content),
                &1u8,
            )
        })
        .unwrap();
    let status = child("edit", dir.path(), 0)
        .env(CHECKOUT, &linked)
        .status()
        .unwrap();
    assert!(status.success());

    let read = |file: FileReference| {
        [
            store.get::<u8>(Table::ItemTree, &content_key(&file.content, 1)),
            store.get::<u8>(Table::Symbols, &path_key(&file.identity, &file.content)),
        ]
    };
    assert_eq!(read(held), [Some(1), Some(1)]);
    assert_eq!(read(edited_file("A.java", 2)), [Some(2), Some(2)]);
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
    let group = root.path().join(GROUP);
    std::fs::create_dir(&group).unwrap();
    let gate = group.join("retention.lock");
    let path = group.join("0000000000000001");
    let mut peer = child("retention_gate", &gate, 0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(peer.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok);
    assert_eq!(reported(&mut lines), "held");
    let started = std::time::Instant::now();
    let result = open_retained(&path);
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
    assert!(open_retained(&path).is_ok());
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
    let valid = legacy.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let unrelated = legacy.join("format-1");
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
    let data = legacy
        .join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION))
        .join("data.mdb");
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

/// REQ-0772: the stores keyed by a project's directory, which a build of an
/// earlier format still uses, stay while a peer has them open and for the
/// limit after their last use, then go. Those of another project stay.
#[test]
fn project_keyed_stores_are_removed_for_their_project_alone() {
    let cache = tempfile::tempdir().unwrap();
    let project = cache.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let root = project.canonicalize().unwrap();
    let key = xxhash_rust::xxh3::xxh3_64(root.as_os_str().as_encoded_bytes());
    let index = cache.path().join("index");
    let own = index.join(format!("{key:016x}-{:016x}", 1));
    let other = index.join(format!("{:016x}-{:016x}", !key, 1));
    for store in [&own, &other] {
        Peer::spawn(store).finish();
        std::fs::write(store.join("opened"), "1").unwrap();
    }
    std::fs::write(index.join(format!("{key:016x}.lock")), "").unwrap();
    let mut peer = Peer::spawn(&own);
    peer.run("write 1 1");
    Store::remove_project_keyed_stores(cache.path(), &project, Duration::ZERO);
    assert!(own.exists(), "a peer has it open");
    peer.finish();
    let limit = vlie_store::UNREFERENCED_RETENTION;
    Store::remove_project_keyed_stores(cache.path(), &project, limit);
    let mut peer = Peer::spawn(&own);
    peer.run("read 1 1");
    peer.finish();

    let format = own.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let last_used = std::time::SystemTime::now() - limit - Duration::from_secs(60);
    for dir in [&own, &format] {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            if entry.file_type().unwrap().is_file() {
                let file = std::fs::File::options()
                    .write(true)
                    .open(entry.path())
                    .unwrap();
                file.set_modified(last_used).unwrap();
            }
        }
    }
    Store::remove_project_keyed_stores(cache.path(), &project, limit);
    assert!(!own.exists());
    assert!(other.join("opened").exists());
}

/// REQ-1155: across processes, a peer acquiring a publisher lease between
/// `update_archives`'s scan and `txn.commit()` still observes the retirement
/// marker and cannot resurrect retired content; once pre-retirement peers end,
/// overlapping post-retirement peers do not pin older retirement markers.
#[test]
fn cross_process_publisher_racing_retirement_commit_and_overlapping_peers() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    let loc = [5u8; 16];
    let (h1, h2, h3) = ([1u8; 16], [2u8; 16], [3u8; 16]);
    store.write(|w| w.update_archives(&[(loc, h1)])).unwrap();

    // Part A: peer1 acquires its publisher lease AFTER `update_archives` scans
    // `publishers/` and BEFORE `txn.commit()` commits the retirement of `h1`.
    let mut peer1 = Peer::spawn(dir.path());
    store
        .write(|w| {
            w.update_archives(&[(loc, h2)])?;
            peer1.run("pub-begin 0 0");
            Ok(())
        })
        .unwrap();

    // While peer1 holds its pre-retirement lease, the marker cannot be pruned.
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert!(store.write(|w| w.archive_retired(&h1)).unwrap());

    // peer1 attempts to publish `h1` (expecting published == false -> 0); its
    // commit rejects `h1` and prunes the marker.
    peer1.run("pub-publish 1 0");
    assert!(
        store
            .get::<u32>(Table::Stubs, &vlie_store::archive_key(&h1, "p/Peer.class"))
            .is_none()
    );
    assert!(!store.write(|w| w.archive_retired(&h1)).unwrap());

    // Part B: overlapping peer processes: peer1 begins before retiring `h2`,
    // peer2 begins AFTER retiring `h2`. Once peer1 drops its lease, `retired:h2`
    // prunes immediately even though peer2 still holds an active lease.
    peer1.run("pub-begin 0 0");
    store.write(|w| w.update_archives(&[(loc, h3)])).unwrap();
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert!(store.write(|w| w.archive_retired(&h2)).unwrap());

    let mut peer2 = Peer::spawn(dir.path());
    peer2.run("pub-begin 0 0");
    peer1.run("pub-drop 0 0");

    assert_eq!(
        store.prune_retired_archives().unwrap(),
        1,
        "post-retirement peer2 must not pin retired:h2 once pre-retirement peer1 ends"
    );
    assert!(!store.write(|w| w.archive_retired(&h2)).unwrap());

    // peer2 can still publish current `h3` (expecting published == true -> 1).
    peer2.run("pub-publish 3 1");
    assert_eq!(
        store.get::<u32>(Table::Stubs, &vlie_store::archive_key(&h3, "p/Peer.class")),
        Some(3)
    );
    peer1.finish();
    peer2.finish();
}
