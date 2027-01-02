// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stores in the places earlier builds kept them, which go once unused, and
//! never with anything beside them.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use vlie_store::{STORE_FORMAT_VERSION, Store};

use crate::support::peer::{hold, lock_file};
use crate::support::{LONG, format_dir, small};

/// Make a store at `dir`, as a build that ended left it.
fn closed_store(dir: &Path) {
    drop(small().open(dir).unwrap());
}

/// A project whose store lies in its own directory.
struct Project {
    root: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        closed_store(&root.path().join(".vlie/cache/index"));
        Self { root }
    }

    fn index(&self) -> PathBuf {
        self.root.path().join(".vlie/cache/index")
    }

    fn format(&self) -> PathBuf {
        format_dir(&self.index())
    }

    fn clean_up(&self) {
        Store::remove_legacy_workspace_store(self.root.path());
    }
}

#[test]
fn an_unused_store_in_a_project_is_removed() {
    let project = Project::new();
    project.clean_up();
    assert!(!project.index().exists());
    assert!(project.root.path().join(".vlie/cache").exists());
    // Nothing is left to do, and that is no error.
    project.clean_up();
    Store::remove_legacy_workspace_store(Path::new("/nowhere/at/all"));
}

/// Every format of the store goes, whichever build made it, with the files of
/// publishers that were killed.
#[test]
fn a_store_goes_with_every_format_and_file_it_may_have() {
    let project = Project::new();
    let older = project.index().join("format-2");
    std::fs::create_dir_all(older.join("publishers")).unwrap();
    for name in [
        "data.mdb",
        "lock.mdb",
        "recovery.lock",
        "writer.lock",
        "turnstile.lock",
        "waiters.lock",
        "corrupt",
        "publishers/p-1-a.lock",
        "publishers/p-1-a.seq",
        "publishers/t-2-b.lock",
    ] {
        std::fs::write(older.join(name), "").unwrap();
    }
    project.clean_up();
    assert!(!project.index().exists());
}

#[test]
fn a_store_in_use_by_a_peer_stays_until_it_ends() {
    let project = Project::new();
    let peer = lock_file(&project.format(), "recovery.lock");
    peer.lock_shared().unwrap();
    project.clean_up();
    assert!(project.format().join("data.mdb").exists());
    drop(peer);
    project.clean_up();
    assert!(!project.index().exists());
}

/// Whether the store in a project survives with `name` in its format
/// directory.
fn keeps(name: &str) -> bool {
    let project = Project::new();
    let extra = project.format().join(name);
    std::fs::create_dir_all(extra.parent().unwrap()).unwrap();
    std::fs::write(&extra, "keep").unwrap();
    project.clean_up();
    let kept = project.format().join("data.mdb").exists();
    assert_eq!(extra.exists(), kept, "all or nothing");
    kept
}

/// A directory with one file that no store writes isn't a store's, so nothing
/// of it is removed.
#[test]
fn a_store_with_a_file_of_someone_else_stays_whole() {
    for name in [
        "notes",
        "data.mdb.bak",
        "publishers/notes",
        "publishers/x-1.lock",
        "publishers/p-1-a.txt",
        "corrupt/notes",
    ] {
        assert!(keeps(name), "{name}");
    }
    for name in ["corrupt", "publishers/p-1-a.lock", "publishers/p-1-a.seq"] {
        assert!(!keeps(name), "{name}");
    }
}

/// A directory without all three files that every format has, or whose name is
/// no number as this build writes it, isn't a format.
#[test]
fn a_directory_that_only_resembles_a_format_stays() {
    for name in ["data.mdb", "lock.mdb"] {
        let project = Project::new();
        std::fs::remove_file(project.format().join(name)).unwrap();
        project.clean_up();
        assert!(project.format().join("recovery.lock").exists(), "{name}");
    }
    for name in ["format-", "format-x", "format-03", "format-+3", "forma-3"] {
        let project = Project::new();
        let renamed = project.index().join(name);
        std::fs::rename(project.format(), &renamed).unwrap();
        project.clean_up();
        assert!(renamed.join("data.mdb").exists(), "{name}");
    }
}

/// What stands beside the formats stays, and the directory with it, while
/// each format that is one still goes.
#[test]
fn unrecognized_content_beside_a_format_stays() {
    let project = Project::new();
    let unrelated = project.index().join("format-1");
    let other = project.index().join("precious");
    for dir in [&unrelated, &other] {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("notes"), "keep").unwrap();
    }
    project.clean_up();
    assert!(!project.format().exists());
    for dir in [&unrelated, &other] {
        assert_eq!(std::fs::read_to_string(dir.join("notes")).unwrap(), "keep");
    }
}

/// A link could lead the removal out of the project, so a store behind one,
/// at any level, is left alone.
#[cfg(unix)]
#[test]
fn a_store_behind_a_link_stays() {
    use std::os::unix::fs::symlink;

    let outside = Project::new();
    let data = outside.format().join("data.mdb");
    let before = std::fs::read(&data).unwrap();
    for linked in [
        ".vlie",
        ".vlie/cache",
        ".vlie/cache/index",
        ".vlie/cache/index/format-4",
        ".vlie/cache/index/format-4/data.mdb",
    ] {
        let root = tempfile::tempdir().unwrap();
        let link = root.path().join(linked);
        if linked.ends_with("data.mdb") {
            closed_store(&root.path().join(".vlie/cache/index"));
            std::fs::remove_file(&link).unwrap();
        } else {
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        }
        symlink(outside.root.path().join(linked), &link).unwrap();
        Store::remove_legacy_workspace_store(root.path());
        assert!(link.symlink_metadata().is_ok(), "{linked}");
        assert_eq!(std::fs::read(&data).unwrap(), before, "{linked}");
    }
    assert_eq!(STORE_FORMAT_VERSION, 4, "the links name this format");

    // A link that leads nowhere outside is one all the same.
    let project = Project::new();
    let publishers = project.format().join("publishers");
    std::fs::remove_dir(&publishers).unwrap();
    symlink(project.root.path(), &publishers).unwrap();
    project.clean_up();
    assert!(project.format().join("data.mdb").exists());
}

/// A cache with the stores that earlier builds named by a project's directory
/// alone.
struct Cache {
    dir: tempfile::TempDir,
}

impl Cache {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for project in ["project", "sibling"] {
            std::fs::create_dir(dir.path().join(project)).unwrap();
        }
        Self { dir }
    }

    fn key(&self, project: &str) -> String {
        let root = self.dir.path().join(project).canonicalize().unwrap();
        let digest = xxhash_rust::xxh3::xxh3_64(root.as_os_str().as_encoded_bytes());
        format!("{digest:016x}")
    }

    fn index(&self) -> PathBuf {
        self.dir.path().join("index")
    }

    fn gate(&self, project: &str) -> PathBuf {
        self.index().join(format!("{}.lock", self.key(project)))
    }

    /// Make the store `salt` of `project`, as an earlier build did.
    fn store(&self, project: &str, salt: &str) -> PathBuf {
        let dir = self.index().join(format!("{}-{salt}", self.key(project)));
        closed_store(&dir);
        std::fs::write(dir.join("opened"), "1").unwrap();
        std::fs::write(self.gate(project), "").unwrap();
        dir
    }

    fn clean_up(&self, idle: Duration) {
        let project = self.dir.path().join("project");
        Store::remove_project_keyed_stores(self.dir.path(), &project, idle);
    }
}

const FIRST: &str = "0000000000000001";
const SECOND: &str = "000000000000000a";

/// The stores of one project go and those of another stay, with the gate of
/// each. The directory of them all goes with the last.
#[test]
fn the_stores_named_by_a_project_go_for_that_project_alone() {
    let cache = Cache::new();
    let own = [FIRST, SECOND].map(|salt| cache.store("project", salt));
    let other = cache.store("sibling", FIRST);
    cache.clean_up(Duration::ZERO);
    assert!(!own.iter().any(|store| store.exists()));
    assert!(!cache.gate("project").exists());
    assert!(other.join("opened").exists());
    assert!(cache.gate("sibling").exists());

    let sibling = cache.dir.path().join("sibling");
    Store::remove_project_keyed_stores(cache.dir.path(), &sibling, Duration::ZERO);
    assert!(!cache.index().exists());
    // Without them there is nothing to do.
    cache.clean_up(Duration::ZERO);
}

fn set_used(dir: &Path, at: SystemTime) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(at).unwrap();
        }
    }
}

/// An earlier build may still run, so its store stays until no file of it
/// changed for the limit. A file from ahead of the clock changed just now.
#[test]
fn a_store_used_within_the_limit_stays() {
    let now = SystemTime::now();
    let minute = Duration::from_secs(60);
    for (record, data, kept) in [
        (now - LONG, now - LONG, false),
        (now, now - LONG, true),
        (now - LONG, now, true),
        (now - LONG, now + 60 * minute, true),
    ] {
        let cache = Cache::new();
        let store = cache.store("project", FIRST);
        set_used(&store, record);
        set_used(&format_dir(&store), data);
        cache.clean_up(LONG);
        assert_eq!(store.exists(), kept, "{record:?} {data:?}");
        assert_eq!(cache.gate("project").exists(), kept);
    }
}

/// A peer that is opening one of the stores holds the gate, and one that has a
/// store open its recovery lock. Neither loses anything.
#[test]
fn a_peer_keeps_the_stores_named_by_its_project() {
    let cache = Cache::new();
    let store = cache.store("project", FIRST);
    let gate = hold(&cache.index(), &format!("{}.lock", cache.key("project")));
    cache.clean_up(Duration::ZERO);
    assert!(store.join("opened").exists());
    drop(gate);

    let peer = lock_file(&format_dir(&store), "recovery.lock");
    peer.lock_shared().unwrap();
    let unused = cache.store("project", SECOND);
    cache.clean_up(Duration::ZERO);
    assert!(store.join("opened").exists());
    assert!(!unused.exists(), "the others go all the same");
    assert!(cache.gate("project").exists(), "a peer may still need it");
    drop(peer);
    cache.clean_up(Duration::ZERO);
    assert!(!cache.index().exists());
}

/// A name that isn't the project's digest and a salt names no store of the
/// project, and a store with more in it isn't only a store.
#[test]
fn what_is_no_store_of_the_project_stays() {
    let cache = Cache::new();
    let odd =
        ["1", "000000000000000g", "00000000000000001"].map(|salt| cache.store("project", salt));
    let extra = cache.store("project", FIRST);
    std::fs::write(extra.join("notes"), "keep").unwrap();
    cache.clean_up(Duration::ZERO);
    for store in odd {
        assert!(format_dir(&store).join("data.mdb").exists());
    }
    assert!(!format_dir(&extra).exists(), "the unused format goes");
    assert!(extra.join("opened").exists(), "and nothing else");
    assert!(extra.join("notes").exists());
}

/// Without a gate no build of that time made the stores, and a cache reached
/// through a link may be anyone's.
#[cfg(unix)]
#[test]
fn stores_without_a_gate_or_behind_a_link_stay() {
    let cache = Cache::new();
    let store = cache.store("project", FIRST);
    std::fs::remove_file(cache.gate("project")).unwrap();
    cache.clean_up(Duration::ZERO);
    assert!(store.join("opened").exists());
    std::fs::write(cache.gate("project"), "").unwrap();

    let moved = cache.dir.path().join("moved");
    std::fs::rename(cache.index(), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, cache.index()).unwrap();
    cache.clean_up(Duration::ZERO);
    assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 2);
}
