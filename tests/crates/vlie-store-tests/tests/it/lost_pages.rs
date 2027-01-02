// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pages of the data file that fail under a live store, as failing storage
//! makes them, while the length of the file says nothing. Each test takes
//! away one page after the other.

use std::sync::Arc;
use std::time::Duration;

use vlie_store::{
    Checkout, FileReference, Store, StoreOptions, Table, content_key, inspect, path_key,
};

use crate::support::pages::{Loss, Mapping};
use crate::support::peer::hold;
use crate::support::{LONG, file, format_dir, page_size, retire, small};

const LOSSES: [Loss; 2] = [Loss::Denied, Loss::Unbacked];
const ARCHIVE: ([u8; 16], [u8; 16]) = ([1; 16], [2; 16]);

/// A store with entries of every kind in more than one page per table, which
/// each loss that is noticed sets aside.
struct Victim {
    dir: tempfile::TempDir,
    main: Checkout,
    held: Vec<FileReference>,
    store: Option<Arc<Store>>,
}

impl Victim {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut victim = Self {
            main: Checkout::new(dir.path()),
            held: (1..=40).map(|n| file(&format!("F{n}.java"), n)).collect(),
            dir,
            store: None,
        };
        victim.reopen();
        let (main, held) = (&victim.main, &victim.held);
        let store = victim.store();
        store
            .write(|w| {
                for file in held {
                    w.put_raw(Table::ItemTree, &content_key(&file.content, 1), &[1; 200])?;
                    let key = path_key(&file.identity, &file.content);
                    w.put_raw(Table::Usage, &key, &main.id())?;
                }
                // Reclaim finds no time for this one.
                w.put_raw(Table::ItemTree, &content_key(&[99; 16], 1), b"orphan")?;
                let big = vec![7; 3 * page_size()];
                w.put_raw(Table::Stubs, b"big", &big)?;
                w.put_raw(Table::Stubs, b"small", b"value")
            })
            .unwrap();
        store.reference_exactly(main, held).unwrap();
        store.write(|w| w.update_archives(&[ARCHIVE])).unwrap();
        victim
    }

    fn store(&self) -> &Arc<Store> {
        self.store.as_ref().unwrap()
    }

    /// Open the store again with its data file as it was. The marker is the
    /// only trace of a loss, since no page was written.
    fn reopen(&mut self) {
        drop(self.store.take());
        let _ = std::fs::remove_file(format_dir(self.dir.path()).join("corrupt"));
        let store = StoreOptions {
            writer_wait: Duration::ZERO,
            ..small()
        }
        .open(self.dir.path())
        .unwrap();
        store.retire_claims_with(Table::Usage, retire);
        self.store = Some(store);
    }
}

/// Run `read`, which says what it found, with each page lost in turn. It
/// finds what it finds in a whole file, or sets the store aside, and the
/// fault handler never puts a page of zeros under LMDB for it.
fn survives(victim: &mut Victim, name: &str, read: impl Fn(&Victim) -> String) {
    let whole = read(victim);
    assert!(!victim.store().is_corrupt(), "{name}: {whole}");
    for loss in LOSSES {
        let mut noticed = 0;
        for page in 0..Mapping::of(&format_dir(victim.dir.path())).pages() {
            let mapping = Mapping::of(&format_dir(victim.dir.path()));
            mapping.lose(page, loss);
            let found = read(victim);
            let still_lost = mapping.still_lost(page, loss);
            mapping.restore(page, loss);
            assert!(still_lost, "{name}: page {page} became zeros");
            if victim.store().is_corrupt() {
                noticed += 1;
                assert!(format_dir(victim.dir.path()).join("corrupt").exists());
                victim.reopen();
            } else {
                assert_eq!(found, whole, "{name}: {loss:?} page {page}");
            }
        }
        // Both header pages, and at least the root of some table.
        assert!(noticed >= 3, "{name}: {loss:?} was noticed {noticed} times");
    }
    assert_eq!(read(victim), whole, "{name}: the file itself is unharmed");
}

#[test]
fn lookups_of_values_survive_the_loss_of_any_page() {
    let mut victim = Victim::new();
    survives(&mut victim, "one value", |victim| {
        let store = victim.store();
        store
            .get_checked(Table::Stubs, b"big", |payload| {
                payload == vec![7; 3 * page_size()]
            })
            .to_string()
    });
    survives(&mut victim, "many values", |victim| {
        let store = victim.store();
        let keys = [&b"small"[..], b"absent", b"big"];
        let found = store.get_each_with(Table::Stubs, &keys, |payload| {
            (payload.len(), xxhash_rust::xxh3::xxh3_64(payload))
        });
        format!("{found:?}")
    });
    survives(&mut victim, "presence", |victim| {
        let keys: Vec<_> = victim
            .held
            .iter()
            .map(|file| content_key(&file.content, 1).to_vec())
            .collect();
        let tables = [Table::ItemTree, Table::Usage];
        format!("{:?}", victim.store().present_masks(&keys, &tables))
    });
}

#[test]
fn lookups_of_records_survive_the_loss_of_any_page() {
    let mut victim = Victim::new();
    survives(&mut victim, "archives", |victim| {
        victim.store().archives_registered(&[ARCHIVE]).to_string()
    });
    survives(&mut victim, "references", |victim| {
        let store = victim.store();
        format!("{:?}", store.holds_all(&victim.main, &victim.held))
    });
    survives(&mut victim, "an unchanged replacement", |victim| {
        let store = victim.store();
        format!("{:?}", store.reference_exactly(&victim.main, &victim.held))
    });
    survives(&mut victim, "a publisher's sequence", |victim| {
        format!("{:?}", victim.store().publisher_lease().map(drop))
    });
}

/// Every scan of the pass runs before the first write it needs, which a peer
/// keeps from it.
#[test]
fn a_reclaim_scan_survives_the_loss_of_any_page() {
    let mut victim = Victim::new();
    let _peer = hold(&format_dir(victim.dir.path()), "writer.lock");
    for limit in [Duration::ZERO, LONG] {
        survives(&mut victim, "reclaim", |victim| {
            format!("{:?}", victim.store().reclaim(limit))
        });
    }
}

#[test]
fn an_inspection_of_a_live_store_survives_the_loss_of_any_page() {
    let mut victim = Victim::new();
    survives(&mut victim, "inspect", |victim| {
        // Opening the store again after a loss adds to the size of the file.
        format!(
            "{:?}",
            inspect(victim.dir.path()).map(|status| status.tables)
        )
    });
}
