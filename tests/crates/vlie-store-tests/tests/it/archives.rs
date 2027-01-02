// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The registry of classpath archives, which decides the library entries
//! that may exist.

use std::collections::BTreeMap;

use vlie_store::{Store, Table, archive_key};

use crate::support::{Random, payload, raw, store};

type Hash = [u8; 16];

fn put_archive(store: &Store, content: &Hash) {
    store
        .write(|w| {
            w.put_raw(Table::Stubs, &archive_key(content, "p/A"), b"stub")?;
            w.put_raw(Table::Stubs, &archive_key(content, "p/B"), b"stub")?;
            w.put_raw(Table::DeclIndex, content, b"index")
        })
        .unwrap();
}

/// How many of the three entries of `content` are stored.
fn entries(store: &Store, content: &Hash) -> usize {
    let stubs = ["p/A", "p/B"].map(|name| archive_key(content, name));
    stubs
        .iter()
        .filter(|key| payload(store, Table::Stubs, key).is_some())
        .count()
        + usize::from(payload(store, Table::DeclIndex, content).is_some())
}

fn update(store: &Store, archives: &[(Hash, Hash)]) {
    store.write(|w| w.update_archives(archives)).unwrap();
}

fn publishable(store: &Store, location: Option<&Hash>, content: &Hash) -> bool {
    store
        .write(|w| w.archive_publishable(location, content))
        .unwrap()
}

#[test]
fn a_replaced_archive_loses_its_entries_alone() {
    let (_dir, store) = store();
    let [first, second] = [[1; 16], [2; 16]];
    let [old, new, other] = [[10; 16], [11; 16], [12; 16]];
    for content in [&old, &new, &other] {
        put_archive(&store, content);
    }
    update(&store, &[(first, old), (second, other)]);
    update(&store, &[(first, new)]);
    assert_eq!(entries(&store, &old), 0);
    assert_eq!(entries(&store, &new), 3);
    assert_eq!(entries(&store, &other), 3, "a location not named stays");
}

/// An archive that two locations hold goes with the last of them.
#[test]
fn a_content_another_location_holds_keeps_its_entries() {
    let (_dir, store) = store();
    let [first, second] = [[1; 16], [2; 16]];
    let [shared, new] = [[10; 16], [11; 16]];
    put_archive(&store, &shared);
    update(&store, &[(first, shared), (second, shared)]);
    update(&store, &[(first, new)]);
    assert_eq!(entries(&store, &shared), 3);
    assert!(publishable(&store, Some(&second), &shared));
    update(&store, &[(second, new)]);
    assert_eq!(entries(&store, &shared), 0);
    assert!(!publishable(&store, None, &shared));
}

/// One update may swap two archives. Neither goes, because each is still
/// somewhere on the classpath.
#[test]
fn archives_that_swap_locations_keep_their_entries() {
    let (_dir, store) = store();
    let [first, second] = [[1; 16], [2; 16]];
    let [a, b] = [[10; 16], [11; 16]];
    put_archive(&store, &a);
    put_archive(&store, &b);
    update(&store, &[(first, a), (second, b)]);
    update(&store, &[(first, b), (second, a)]);
    assert_eq!((entries(&store, &a), entries(&store, &b)), (3, 3));
}

#[test]
fn archives_are_registered_only_as_the_last_update_gave_them() {
    let (_dir, store) = store();
    let [first, second] = [[1; 16], [2; 16]];
    let [a, b] = [[10; 16], [11; 16]];
    assert!(store.archives_registered(&[]));
    assert!(!store.archives_registered(&[(first, a)]));
    update(&store, &[(first, a)]);
    assert!(store.archives_registered(&[(first, a)]));
    assert!(!store.archives_registered(&[(first, b)]), "another content");
    assert!(
        !store.archives_registered(&[(second, a)]),
        "another location"
    );
    assert!(!store.archives_registered(&[(first, a), (second, b)]));
    update(&store, &[(first, b), (second, a)]);
    assert!(store.archives_registered(&[(second, a), (first, b)]));
    assert!(!store.archives_registered(&[(first, a)]));
}

/// A registry that lost one of its two records doesn't count as registered,
/// so the caller's update repairs it. So does one whose record is malformed,
/// which names no content to retire.
#[test]
fn a_half_registered_archive_is_registered_again() {
    let [location, content] = [[1; 16], [10; 16]];
    let by_location = [&b"archive:"[..], &location].concat();
    let by_content = [&b"content:"[..], &content, &location].concat();
    type Damage<'a> = Box<dyn FnOnce(&mut raw::Records) + 'a>;
    let damages: [Damage; 3] = [
        Box::new(|records| assert!(records.delete("meta", &by_location))),
        Box::new(|records| assert!(records.delete("meta", &by_content))),
        Box::new(|records| records.put("meta", &by_location, b"short")),
    ];
    for damage in damages {
        let mut shared = crate::support::Shared::new();
        put_archive(shared.store(), &content);
        update(shared.store(), &[(location, content)]);
        shared.edit(damage);
        let store = shared.store();
        assert!(!store.archives_registered(&[(location, content)]));
        update(store, &[(location, content)]);
        assert!(store.archives_registered(&[(location, content)]));
        assert_eq!(entries(store, &content), 3);
        assert!(!store.is_corrupt());
    }
}

/// An archive that nobody registered, as one outside every classpath, may be
/// published. A registered location accepts the content it holds now alone.
#[test]
fn a_location_accepts_the_content_it_holds_alone() {
    let (_dir, store) = store();
    let [location, unknown] = [[1; 16], [2; 16]];
    let [old, new, loose] = [[10; 16], [11; 16], [12; 16]];
    update(&store, &[(location, old)]);
    assert!(publishable(&store, Some(&location), &old));
    assert!(publishable(&store, None, &loose));
    assert!(publishable(&store, Some(&unknown), &loose));
    assert!(!publishable(&store, Some(&location), &loose));

    update(&store, &[(location, new)]);
    store.publish_with_leases(Vec::new(), |_| Ok(())).unwrap();
    assert!(
        publishable(&store, None, &old),
        "no marker is left of the old content"
    );
    assert!(
        !publishable(&store, Some(&location), &old),
        "its former location still refuses it"
    );
    assert!(publishable(&store, Some(&location), &new));
}

/// A content that comes back to the classpath is wanted again.
#[test]
fn a_content_that_returns_is_publishable_again() {
    let (_dir, store) = store();
    let location = [1; 16];
    let [a, b] = [[10; 16], [11; 16]];
    let _keeps_markers = store.publisher_lease().unwrap();
    update(&store, &[(location, a)]);
    update(&store, &[(location, b)]);
    assert!(!publishable(&store, None, &a));
    update(&store, &[(location, a)]);
    assert!(publishable(&store, Some(&location), &a));
    assert!(!publishable(&store, None, &b));
}

/// After any sequence of updates the stubs that are left are those of the
/// contents some location still holds, and of contents no location ever held.
#[test]
fn random_updates_leave_the_entries_of_held_contents() {
    let (_dir, store) = store();
    let mut random = Random(0x1155);
    let contents: Vec<Hash> = (10u8..16).map(|byte| [byte; 16]).collect();
    let mut held: BTreeMap<Hash, Hash> = BTreeMap::new();
    for round in 0..40 {
        let mut update_now = BTreeMap::new();
        for _ in 0..=random.below(3) {
            let location = [u8::try_from(random.below(4)).unwrap(); 16];
            update_now.insert(location, contents[random.below(contents.len())]);
        }
        let before: Vec<Hash> = held.values().copied().collect();
        let archives: Vec<_> = update_now.iter().map(|(l, c)| (*l, *c)).collect();
        let left = store
            .write(|w| {
                for content in &contents {
                    w.put_raw(Table::Stubs, &archive_key(content, "p/A"), b"stub")?;
                    w.put_raw(Table::Stubs, &archive_key(content, "p/B"), b"stub")?;
                    w.put_raw(Table::DeclIndex, content, b"index")?;
                }
                w.update_archives(&archives)?;
                contents
                    .iter()
                    .map(|content| w.archive_publishable(None, content))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        held.extend(update_now);
        for (content, publishable) in contents.iter().zip(left) {
            let replaced = before.contains(content) && !held.values().any(|c| c == content);
            let expected = if replaced { 0 } else { 3 };
            assert_eq!(
                entries(&store, content),
                expected,
                "round {round}: {content:?}"
            );
            // No publisher is waiting, so the markers of earlier rounds are
            // gone and only this round's are left.
            assert_eq!(publishable, !replaced, "round {round}: {content:?}");
        }
        let all: Vec<_> = held.iter().map(|(l, c)| (*l, *c)).collect();
        assert!(store.archives_registered(&all));
    }
}
