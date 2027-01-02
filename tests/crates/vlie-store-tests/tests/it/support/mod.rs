// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixtures that hold a store from outside, as a caller, a peer process or
//! the file system does.

pub(crate) mod events;
#[cfg(target_os = "linux")]
pub(crate) mod pages;
pub(crate) mod peer;
pub(crate) mod raw;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustc_hash::FxHashSet;
use vlie_store::{
    Checkout, CheckoutId, FileReference, STORE_FORMAT_VERSION, Store, StoreError, StoreOptions,
    Table, content_key, path_identity, path_key,
};

pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Far longer than any step of a test takes on a loaded machine.
pub(crate) const LONG: Duration = Duration::from_secs(60);

/// The map every test store starts with, unless it needs the shipped one.
pub(crate) const SMALL_MAP: usize = 1 << 20;

/// Limits that keep a test store small and a refused write fast.
pub(crate) fn small() -> StoreOptions {
    StoreOptions {
        map_size: SMALL_MAP,
        writer_wait: Duration::from_millis(50),
        ..StoreOptions::default()
    }
}

/// The size of the pages that both LMDB and the system map.
pub(crate) fn page_size() -> usize {
    #[cfg(unix)]
    // SAFETY: asks for a constant of the system.
    let size = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap();
    #[cfg(not(unix))]
    let size = 4096;
    size
}

/// A store in a directory of its own.
pub(crate) fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = small().open(dir.path()).unwrap();
    (dir, store)
}

/// The directory of the current format below the store root `dir`.
pub(crate) fn format_dir(dir: &Path) -> PathBuf {
    dir.join(format!("format-{STORE_FORMAT_VERSION}"))
}

/// The payload bytes stored under `key`.
/// Whether some process has the store at `dir` open. An open store shares the
/// lock that a recovery takes alone.
pub(crate) fn is_open(dir: &Path) -> bool {
    std::fs::File::open(format_dir(dir).join("recovery.lock"))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

pub(crate) fn payload(store: &Store, table: Table, key: &[u8]) -> Option<Vec<u8>> {
    store
        .get_each_with(table, &[key], <[u8]>::to_vec)
        .pop()
        .flatten()
}

/// Milliseconds since the epoch, as the store's records count them.
pub(crate) fn now_ms() -> u64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    u64::try_from(elapsed.as_millis()).unwrap()
}

/// Call `ready` every two milliseconds until it holds.
pub(crate) fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + LONG;
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "never saw {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Numbers that look random and are the same in every run.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    pub(crate) fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

/// The file at `path` with the content hash made of the byte `content`.
pub(crate) fn file(path: &str, content: u8) -> FileReference {
    FileReference {
        identity: path_identity(None, path),
        content: [content; 16],
    }
}

/// The `index`th of any number of files with contents of their own.
pub(crate) fn numbered_file(index: u32) -> FileReference {
    let mut content = [0u8; 16];
    content[..4].copy_from_slice(&index.to_be_bytes());
    FileReference {
        identity: path_identity(None, &format!("src/F{index}.java")),
        content,
    }
}

/// A store shared by checkouts, which a test closes to edit its records.
pub(crate) struct Shared {
    cache: tempfile::TempDir,
    roots: tempfile::TempDir,
    options: StoreOptions,
    store: Option<Arc<Store>>,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self::within(small())
    }

    pub(crate) fn within(options: StoreOptions) -> Self {
        let mut shared = Self {
            cache: tempfile::tempdir().unwrap(),
            roots: tempfile::tempdir().unwrap(),
            options,
            store: None,
        };
        shared.reopen();
        shared
    }

    pub(crate) fn store(&self) -> &Arc<Store> {
        self.store.as_ref().unwrap()
    }

    pub(crate) fn dir(&self) -> &Path {
        self.cache.path()
    }

    fn reopen(&mut self) {
        self.store = Some(self.options.open(self.cache.path()).unwrap());
    }

    /// Close the store for good.
    pub(crate) fn close(&mut self) {
        let store = self.store.take().unwrap();
        assert_eq!(Arc::strong_count(&store), 1, "the store stays open");
    }

    /// Edit the records of the closed store, then open it again.
    pub(crate) fn edit<R>(&mut self, edit: impl FnOnce(&mut raw::Records) -> R) -> R {
        self.close();
        let result = raw::edit(self.cache.path(), edit);
        self.reopen();
        result
    }

    /// Move every recorded touch and checkout time `age` into the past.
    pub(crate) fn age(&mut self, age: Duration) {
        let age = u64::try_from(age.as_millis()).unwrap();
        self.edit(|records| {
            for prefix in [&b"touch:"[..], b"checkout:"] {
                for (key, mut value) in records.entries("meta", prefix) {
                    let at = u64::from_le_bytes(*value.first_chunk().unwrap());
                    value[..8].copy_from_slice(&(at - age).to_le_bytes());
                    records.put("meta", &key, &value);
                }
            }
        });
    }

    pub(crate) fn checkout(&self, name: &str) -> Checkout {
        let root = self.roots.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        Checkout::new(&root)
    }

    /// Store an entry of `file` in a content table and a path table.
    pub(crate) fn put(&self, file: FileReference) {
        self.put_all(&[file]);
    }

    pub(crate) fn put_all(&self, files: &[FileReference]) {
        self.store()
            .write(|w| {
                for file in files {
                    w.put(Table::ItemTree, &content_key(&file.content, 1), &1u8)?;
                    let key = path_key(&file.identity, &file.content);
                    w.put(Table::Symbols, &key, &1u8)?;
                }
                Ok(())
            })
            .unwrap();
    }

    /// Whether the content entry and the path entry of `file` are stored.
    pub(crate) fn holds(&self, file: FileReference) -> [bool; 2] {
        let path = path_key(&file.identity, &file.content);
        [
            payload(
                self.store(),
                Table::ItemTree,
                &content_key(&file.content, 1),
            )
            .is_some(),
            payload(self.store(), Table::Symbols, &path).is_some(),
        ]
    }
}

/// Retire synthetic claims by their complete checkout identities.
pub(crate) fn retire(
    stored: &[u8],
    holders: &FxHashSet<CheckoutId>,
) -> Result<Option<Vec<u8>>, StoreError> {
    let (claims, remainder) = stored.as_chunks::<16>();
    if !remainder.is_empty() {
        return Err(StoreError::Corrupt {
            table: Table::Usage.name(),
        });
    }
    let left: Vec<u8> = claims
        .iter()
        .filter(|claim| holders.contains(*claim))
        .flatten()
        .copied()
        .collect();
    Ok((!left.is_empty()).then_some(left))
}
