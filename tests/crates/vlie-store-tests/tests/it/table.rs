// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Table names, and the keys that name one file, content or archive entry.

use std::collections::BTreeMap;

use vlie_store::{Keying, Table, archive_key, content_key, path_identity, path_key};

use crate::support::{Random, payload, raw, small};

#[test]
fn every_table_name_resolves_to_its_table_alone() {
    let names: Vec<&str> = Table::ALL.map(Table::name).to_vec();
    assert_eq!(names, raw::TABLES, "the names on disk are the format");
    for table in Table::ALL {
        assert_eq!(Table::from_name(table.name()), Some(table));
    }
    for unknown in ["", "meta", "Stubs", "stub", "stubs ", "item-tree"] {
        assert_eq!(Table::from_name(unknown), None, "{unknown:?}");
    }
}

#[test]
fn every_table_has_a_bit_of_its_own() {
    let mut union = 0u16;
    for table in Table::ALL {
        assert_eq!(table.bit().count_ones(), 1, "{table:?}");
        assert_eq!(union & table.bit(), 0, "{table:?} shares a bit");
        union |= table.bit();
    }
    assert_eq!(union.count_ones() as usize, Table::ALL.len());
}

#[test]
fn a_table_is_shared_by_content_or_by_path_only_when_its_keys_name_a_file() {
    let keyed = |keying| {
        Table::ALL
            .into_iter()
            .filter(|table| table.keying() == keying)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keyed(Keying::Content),
        [
            Table::ItemTree,
            Table::WordIndex,
            Table::Trigrams,
            Table::DeclarationHash,
        ]
    );
    assert_eq!(
        keyed(Keying::Path),
        [
            Table::Symbols,
            Table::TypeIndex,
            Table::Usage,
            Table::SubtypeEdges,
        ]
    );
    assert_eq!(
        keyed(Keying::Other),
        [Table::DeclIndex, Table::Stubs, Table::BodyCost]
    );
}

/// Two modules, names and paths that spell the same text when joined
/// name different files.
#[test]
fn an_identity_keeps_its_parts_apart() {
    let path = "p/Shared.java";
    let identity = path_identity(Some(("app:main", "test")), path);
    assert_ne!(identity, path_identity(Some(("app", "main:test")), path));
    assert_ne!(identity, path_identity(Some(("app:maintest", "")), path));
    assert_ne!(identity, path_identity(None, path));
    assert_ne!(identity, path_identity(None, "app:maintestp/Shared.java"));
    assert_eq!(
        identity,
        path_identity(Some(("app:main", "test")), path),
        "the same file has the same identity"
    );
}

/// One file as a caller names it in the store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Named {
    compilation: Option<(String, String)>,
    path: String,
    content: [u8; 16],
}

impl Named {
    /// A file made of few letters, so that two of them often join to the same
    /// text and often share a path, a compilation or a content.
    fn random(random: &mut Random) -> Self {
        let mut text = |limit: usize| -> String {
            (0..random.below(limit))
                .map(|_| ['a', ':', '/'][random.below(3)])
                .collect()
        };
        let (module, name, path) = (text(3), text(3), text(4));
        Self {
            compilation: (random.below(3) > 0).then_some((module, name)),
            path,
            content: [u8::try_from(random.below(4)).unwrap(); 16],
        }
    }

    fn identity(&self) -> [u8; 16] {
        let compilation = self.compilation.as_ref();
        path_identity(
            compilation.map(|(module, name)| (module.as_str(), name.as_str())),
            &self.path,
        )
    }
}

/// A key of one file is never a key of another, nor the start of one, so
/// neither a lookup nor a removal by prefix reaches another file's entry.
#[test]
fn keys_of_two_files_never_collide_or_start_each_other() {
    let mut random = Random(0x204);
    let mut owners: BTreeMap<Vec<u8>, Named> = BTreeMap::new();
    for _ in 0..4_000 {
        let named = Named::random(&mut random);
        let key = path_key(&named.identity(), &named.content).to_vec();
        if let Some(owner) = owners.insert(key, named.clone()) {
            assert_eq!(owner, named, "two files share a key");
        }
    }
    assert!(owners.len() > 1_000, "only {} distinct files", owners.len());
    let keys: Vec<_> = owners.keys().collect();
    for pair in keys.windows(2) {
        // In sorted order a key's extensions follow it directly.
        assert!(!pair[1].starts_with(pair[0]), "one key starts another");
    }
}

/// The path part of a key is the same for every content of the file, so the
/// contents of one file stay together and apart from every other file's.
#[test]
fn a_path_key_starts_with_its_file_and_ends_with_its_content() {
    let (one, other) = (path_identity(None, "A.java"), path_identity(None, "B.java"));
    let key = path_key(&one, &[7; 16]);
    assert!(key.starts_with(&one) && key.ends_with(&[7; 16]));
    assert!(path_key(&one, &[8; 16]).starts_with(&one));
    assert!(!path_key(&other, &[7; 16]).starts_with(&one));
}

#[test]
fn a_content_key_depends_on_the_text_and_its_language_alone() {
    let key = content_key(&[7; 16], 1);
    assert_eq!(key[..16], [7; 16]);
    assert_eq!(key[16], 1);
    assert_ne!(key, content_key(&[7; 16], 2));
    assert_ne!(key, content_key(&[8; 16], 1));
}

/// An archive's entries share its hash as their prefix, and a name that
/// another name starts with stays a key of its own.
#[test]
fn an_archive_key_keeps_archives_and_names_apart() {
    let mut keys = Vec::new();
    for archive in [[1; 16], [2; 16]] {
        for name in ["", "a", "a/A", "a/A$B", "b"] {
            let key = archive_key(&archive, name);
            assert!(key.starts_with(&archive));
            assert_eq!(key[16..], *name.as_bytes());
            keys.push(key);
        }
    }
    let count = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), count);
}

/// The key a caller builds reaches its own entry and no other on disk.
#[test]
fn entries_of_every_keying_come_back_under_their_own_keys() {
    let dir = tempfile::tempdir().unwrap();
    let store = small().open(dir.path()).unwrap();
    let identity = path_identity(Some(("app", "main")), "p/A.java");
    let keys = [
        (Table::ItemTree, content_key(&[1; 16], 1).to_vec()),
        (Table::ItemTree, content_key(&[1; 16], 2).to_vec()),
        (Table::Symbols, path_key(&identity, &[1; 16]).to_vec()),
        (Table::Symbols, path_key(&identity, &[2; 16]).to_vec()),
        (Table::Stubs, archive_key(&[1; 16], "p/A")),
        (Table::Stubs, archive_key(&[1; 16], "p/A$B")),
    ];
    store
        .write(|w| {
            for (value, (table, key)) in (0u8..).zip(&keys) {
                w.put_raw(*table, key, &[value])?;
            }
            Ok(())
        })
        .unwrap();
    for (value, (table, key)) in (0u8..).zip(&keys) {
        assert_eq!(payload(&store, *table, key), Some(vec![value]), "{key:?}");
    }
}
