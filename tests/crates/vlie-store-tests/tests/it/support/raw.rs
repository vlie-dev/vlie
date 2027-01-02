// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads and writes the records of a closed store as bytes, in the layout the
//! persistent store specification gives, without the store's own code.

use std::path::Path;

use heed::types::Bytes;
use heed::{CommitOrAbort, Database, EnvOpenOptions, RwTxn, WithoutTls};

type Db = Database<'static, Bytes, Bytes>;

/// One transaction over every record of a closed store.
pub(crate) struct Records<'t> {
    databases: Vec<(String, Db)>,
    txn: RwTxn<'t>,
}

pub(crate) const TABLES: [&str; 11] = [
    "item_tree",
    "decl_index",
    "word_index",
    "trigrams",
    "symbols",
    "declaration_hash",
    "type_index",
    "stubs",
    "usage",
    "body_cost",
    "subtype_edges",
];

/// Open the environment at `path`, which no store of this process has open.
pub(crate) fn environment(path: &Path, map_size: Option<usize>) -> heed::Env<WithoutTls> {
    let mut options = EnvOpenOptions::new().read_txn_without_tls();
    options.max_dbs(32);
    if let Some(map_size) = map_size {
        options.map_size(map_size);
    }
    // SAFETY: the directory belongs to one test, which closed its store.
    unsafe { options.open(path) }.unwrap()
}

/// Create the single database `name` in the format directory `path`.
pub(crate) fn create_table(path: &Path, name: &str) {
    let env = environment(path, None);
    env.create_databases_and_commit(env.write_txn().unwrap(), |opener, txn| {
        opener
            .database_options()
            .types::<Bytes, Bytes>()
            .name(name)
            .create(txn)?;
        Ok::<_, heed::Error>(CommitOrAbort::<_, ()>::Commit(()))
    })
    .unwrap();
}

/// Rewrite the environment at `path` so that its map has room for what it
/// holds and nothing more.
pub(crate) fn fill_map(path: &Path) {
    let data = path.join("data.mdb");
    // The first copy drops the free pages, and the second keeps the map that
    // is then as large as the file.
    for _ in 0..2 {
        let env = environment(path, Some(super::page_size()));
        let mut copy = tempfile::NamedTempFile::new_in(path).unwrap();
        env.copy_to_file(copy.as_file_mut(), heed::CompactionOption::Enabled)
            .unwrap();
        drop(env);
        copy.persist(&data).unwrap();
    }
}

/// Edit the store at `dir` in one transaction, and close it again. It has
/// the databases a store creates, whether or not one ran before.
pub(crate) fn edit<R>(dir: &Path, edit: impl FnOnce(&mut Records) -> R) -> R {
    edit_environment(&super::format_dir(dir), edit)
}

/// [`edit`] for the environment in the format directory `path`.
pub(crate) fn edit_environment<R>(path: &Path, edit: impl FnOnce(&mut Records) -> R) -> R {
    edit_within(path, None, edit)
}

/// [`edit_environment`] in a map of `map_size`, which the edit makes the
/// store's own.
pub(crate) fn edit_within<R>(
    path: &Path,
    map_size: Option<usize>,
    edit: impl FnOnce(&mut Records) -> R,
) -> R {
    std::fs::create_dir_all(path).unwrap();
    let env = environment(path, map_size);
    let CommitOrAbort::<_, ()>::Commit(databases) = env
        .create_databases_and_commit(env.write_txn().unwrap(), |opener, txn| {
            let mut create = |name: &str| {
                opener
                    .database_options()
                    .types::<Bytes, Bytes>()
                    .name(name)
                    .create(txn)
            };
            let mut tables = [create("meta")?; 12];
            for (slot, name) in tables[1..].iter_mut().zip(TABLES) {
                *slot = create(name)?;
            }
            Ok::<_, heed::Error>(CommitOrAbort::Commit(tables))
        })
        .unwrap()
    else {
        unreachable!("the closure commits");
    };
    let names = ["meta"].into_iter().chain(TABLES).map(str::to_owned);
    let mut records = Records {
        databases: names.zip(databases).collect(),
        txn: env.write_txn().unwrap(),
    };
    let result = edit(&mut records);
    records.txn.commit().unwrap();
    result
}

impl Records<'_> {
    fn database(&self, name: &str) -> Db {
        let found = self.databases.iter().find(|(known, _)| known == name);
        found.unwrap_or_else(|| panic!("no table {name}")).1
    }

    pub(crate) fn put(&mut self, table: &str, key: &[u8], value: &[u8]) {
        let db = self.database(table);
        db.put(&mut self.txn, key, value).unwrap();
    }

    pub(crate) fn delete(&mut self, table: &str, key: &[u8]) -> bool {
        let db = self.database(table);
        db.delete(&mut self.txn, key).unwrap()
    }

    pub(crate) fn get(&self, table: &str, key: &[u8]) -> Option<Vec<u8>> {
        let db = self.database(table);
        db.get(&self.txn, key).unwrap().map(<[u8]>::to_vec)
    }

    /// The records of `table` whose keys start with `prefix`, in key order.
    pub(crate) fn entries(&self, table: &str, prefix: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.database(table)
            .iter(&self.txn)
            .unwrap()
            .map(Result::unwrap)
            .filter(|(key, _)| key.starts_with(prefix))
            .map(|(key, value)| (key.to_vec(), value.to_vec()))
            .collect()
    }

    pub(crate) fn number(&self, key: &[u8]) -> Option<u64> {
        let value = self.get("meta", key)?;
        Some(u64::from_le_bytes(value.as_slice().try_into().unwrap()))
    }
}

/// The key an entry of a table has on disk: its version, then the caller's
/// key.
pub(crate) fn versioned(version: u32, key: &[u8]) -> Vec<u8> {
    [&version.to_be_bytes(), key].concat()
}

/// A value as it is on disk: the checksum of the payload, then the payload.
pub(crate) fn framed(payload: &[u8]) -> Vec<u8> {
    let checksum = xxhash_rust::xxh3::xxh3_64(payload).to_le_bytes();
    [&checksum, payload].concat()
}

/// The record of the last declaration of one version of `table`.
pub(crate) fn used_key(table: &str, version: u32) -> Vec<u8> {
    [format!("used:{table}:").as_bytes(), &version.to_be_bytes()].concat()
}

/// Commit directly through LMDB, bypassing the store publication protocol.
/// Returns the physical length and the claimed length.
pub(crate) fn commit_without_reserving(path: &Path) -> [u64; 2] {
    // LMDB reuses pages that a transaction freed for what it commits last, so
    // whether some are left at the end depends on their number.
    for pages in 2..40 {
        edit_environment(path, |records| {
            let key = versioned(0, b"big");
            records.put("stubs", &versioned(0, b"k"), &framed(b"v"));
            records.put("stubs", &key, &vec![1; pages * super::page_size()]);
            assert!(records.delete("stubs", &key));
        });
        let length = std::fs::metadata(path.join("data.mdb")).unwrap().len();
        let counted = environment(path, None).info().last_page_number + 1;
        let whole = (counted * super::page_size()) as u64;
        if length < whole {
            return [length, whole];
        }
    }
    panic!("every commit wrote all pages it counts");
}
