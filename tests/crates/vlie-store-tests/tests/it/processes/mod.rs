// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The store across real processes, for what one process can't stand in for:
//! a process that dies in the middle of its work, maps of one file that grow
//! apart, and a signal that ends the process.
//!
//! Each test re-executes this test binary as a child running one of the
//! `child_*` entry points, selected by environment variables. An entry point
//! returns at once when its variable is unset, so in a normal run it is an
//! empty test.

mod crashes;
#[cfg(unix)]
mod faults;
mod sharing;

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use vlie_store::{PublisherLease, Store, StoreError, StoreOptions, Table, Writer, archive_key};

use crate::support::{payload, small};

const MODE: &str = "VLIE_STORE_TEST_MODE";
const DIR: &str = "VLIE_STORE_TEST_DIR";
const FIRST: &str = "VLIE_STORE_TEST_FIRST";

/// Keys the writer cycles through.
const KEYS: u32 = 4_000;
/// Puts per write transaction.
const BATCH: u32 = 64;
/// Bytes of one large value, so a handful of them outgrow a small map.
const BIG: usize = 256 * 1024;

/// The value stored under `key`: the key itself and a hash of it, so a value
/// filed under the wrong key is detected.
fn value_for(key: u32) -> (u32, u64) {
    (key, xxhash_rust::xxh3::xxh3_64(&key.to_be_bytes()))
}

/// The large value stored under `key`.
fn big_value(key: u32) -> Vec<u8> {
    vec![u8::try_from(key % 251).unwrap() + 1; BIG]
}

/// Whether the store holds the large value of `key`, by both ways to read it.
fn holds(store: &Store, key: u32) -> bool {
    let masks = store.present_masks(&[key.to_be_bytes().to_vec()], &[Table::Stubs]);
    payload(store, Table::Stubs, &key.to_be_bytes()) == Some(big_value(key))
        && masks == [Table::Stubs.bit()]
}

/// The command that runs the entry point `entry` of this module on the store
/// `dir`, which the child reads back with [`asked`].
fn child(entry: &str, dir: &Path, first: u32) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg(format!("processes::{entry}"))
        .args(["--exact", "--nocapture", "--test-threads", "1"])
        .env(MODE, entry)
        .env(DIR, dir)
        .env(FIRST, first.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    command
}

/// What the parent of this process asks the entry point `entry` for, if it
/// asks for that one.
fn asked(entry: &str) -> Option<(PathBuf, u32)> {
    if std::env::var(MODE).ok()? != entry {
        return None;
    }
    let first = std::env::var(FIRST).unwrap().parse().unwrap();
    Some((std::env::var_os(DIR).unwrap().into(), first))
}

/// Print `line` for the parent, behind the marker that tells it from the
/// test harness's own text, which can precede it on the same line.
fn report(line: &str) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "RESULT {line}").unwrap();
    out.flush().unwrap();
}

/// A child process and the pipes its parent drives it through.
struct Peer {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Peer {
    fn spawn(entry: &str, dir: &Path, first: u32) -> Self {
        let mut process = child(entry, dir, first).spawn().unwrap();
        Self {
            input: process.stdin.take().unwrap(),
            output: BufReader::new(process.stdout.take().unwrap()),
            process,
        }
    }

    /// A peer that runs commands on the store until it is told to finish.
    fn driven(dir: &Path) -> Self {
        let mut peer = Self::spawn("child_peer", dir, 0);
        peer.expect("ok");
        peer
    }

    /// The next line the child reports.
    fn reported(&mut self) -> String {
        loop {
            let mut line = String::new();
            let read = self.output.read_line(&mut line).unwrap();
            assert!(read > 0, "the child exited without reporting");
            if let Some((_, result)) = line.split_once("RESULT ") {
                return result.trim_end().to_owned();
            }
        }
    }

    fn expect(&mut self, line: &str) {
        assert_eq!(self.reported(), line);
    }

    fn run(&mut self, command: &str) {
        writeln!(self.input, "{command}").unwrap();
        self.input.flush().unwrap();
        self.expect("ok");
    }

    /// Let the child run to its end.
    fn finish(self) {
        let Self {
            mut process,
            input,
            mut output,
        } = self;
        drop(input);
        // Its last words must not find a closed pipe.
        std::io::copy(&mut output, &mut std::io::sink()).unwrap();
        assert!(process.wait().unwrap().success());
    }

    /// End the child as a crash does.
    fn kill(mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

/// Whether every process that opens `dir` from now on finds a sound store.
fn is_sound(dir: &Path) -> bool {
    let verified = child("child_verify", dir, 0).stdout(Stdio::null()).status();
    verified.unwrap().success()
}

/// Opens the store and checks every key holds nothing or its own value.
#[test]
fn child_verify() {
    let Some((dir, _)) = asked("child_verify") else {
        return;
    };
    holds_no_wrong_value(&Store::shared(&dir).unwrap());
}

/// Check that every key holds nothing or its own value.
fn holds_no_wrong_value(store: &Store) {
    for key in 0..KEYS {
        if let Some(value) = store.get::<(u32, u64)>(Table::ItemTree, &key.to_be_bytes()) {
            assert_eq!(value, value_for(key), "key {key} holds another key's value");
        }
    }
    assert!(!store.is_corrupt(), "a committed value failed its checksum");
}

/// Write one batch of keys from `first`.
fn write_batch(store: &Store, first: u32) -> Result<(), StoreError> {
    store.write(|w| put_batch(w, first))
}

fn put_batch(w: &mut Writer<'_, '_>, first: u32) -> Result<(), StoreError> {
    (0..BATCH).try_for_each(|index| {
        let key = (first + index) % KEYS;
        w.put(Table::ItemTree, &key.to_be_bytes(), &value_for(key))
    })
}

/// Runs each command on the store, and answers `ok` when it has run, so the
/// parent orders its peers without a sleep.
#[test]
fn child_peer() {
    let Some((dir, _)) = asked("child_peer") else {
        return;
    };
    let options = StoreOptions {
        writer_wait: StoreOptions::default().writer_wait,
        ..small()
    };
    let store = options.open(&dir).unwrap();
    report("ok");
    let mut publisher: Option<PublisherLease> = None;
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let words: Vec<&str> = line.split(' ').collect();
        let number = |index: usize| words[index].parse::<u32>().unwrap();
        match words[0] {
            // The large values of so many keys from a first one.
            "write" => {
                for key in number(1)..number(1) + number(2) {
                    store
                        .write(|w| w.put_raw(Table::Stubs, &key.to_be_bytes(), &big_value(key)))
                        .unwrap();
                }
            }
            "read" => {
                for key in number(1)..number(1) + number(2) {
                    assert!(holds(&store, key), "key {key} reads as a miss");
                }
            }
            "begin" => publisher = Some(store.publisher_lease().unwrap()),
            // The content with this digest, which is or isn't retired.
            "publish" => {
                let digest = [u8::try_from(number(1)).unwrap(); 16];
                let published = publisher.take().unwrap().publish(|w| {
                    let wanted = w.archive_publishable(None, &digest)?;
                    if wanted {
                        w.put(Table::Stubs, &archive_key(&digest, "p/Peer"), &number(1))?;
                    }
                    Ok(wanted)
                });
                assert_eq!(published.unwrap(), words[2] == "wanted");
            }
            "end" => drop(publisher.take()),
            other => panic!("unknown command {other}"),
        }
        report("ok");
    }
}

/// Keep this process where it is until its parent kills it. EOF also lets
/// it exit when the parent unwinds and drops its pipe.
fn wait_to_be_killed() {
    std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
}
