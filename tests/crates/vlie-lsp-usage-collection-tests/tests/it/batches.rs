// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Large folders, which are written in transactions of a bounded number of
//! files.

use std::sync::Arc;

use vlie_core::FileId;
use vlie_item_tree::persist::BATCH_FILES;
use vlie_test_mocks::usages::MockUsageStore;

use crate::support::{CONTENT, MainLoop, NOTHING, Stored, removed};

/// The asks of a run with no open file: one before the record of the files,
/// two for each batch that lacks a value, to encode it and to write it, and
/// one at the end.
const fn asks(batches: usize) -> usize {
    1 + 2 * batches + 1
}

/// A folder of `count` files, each of a package of its own text, in a store
/// that lists them last to first. No file is on disk, which a run reads for
/// open documents only.
fn folder(site: &MainLoop, count: usize) -> (Arc<MockUsageStore>, Vec<FileId>) {
    let root = site.root().to_path_buf();
    site.with(|workspace| {
        let mut files: Vec<FileId> = (0..count)
            .map(|n| workspace.add(&root.join(format!("F{n}.java")), &format!("// {n}\n")))
            .collect();
        files.reverse();
        (workspace.shelve(&root, &files), files)
    })
}

fn stored(site: &MainLoop, store: &MockUsageStore, file: FileId) -> Stored {
    site.with(|workspace| workspace.stored(store, file, &workspace.text(file)))
}

#[test]
fn a_folder_is_written_in_batches_of_bounded_size() {
    assert_eq!(BATCH_FILES, 512, "the bound the cases below are made for");
    for (count, batches) in [(0, 0), (1, 1), (512, 1), (513, 2)] {
        let site = MainLoop::start();
        let (store, files) = folder(&site, count);
        assert_eq!(site.persist(), Some(()), "{count} files");
        assert_eq!(site.asks(), asks(batches), "{count} files");
        for file in files.iter().take(1).chain(files.last()) {
            assert_eq!(stored(&site, &store, *file), CONTENT, "{count} files");
        }
    }
}

/// A change between two batches keeps the first, so a workspace edited all
/// the time still gets its values stored, and the files are written in the
/// order of the store's membership.
#[test]
fn a_change_between_batches_keeps_the_first_in_order_of_membership() {
    let site = MainLoop::start();
    let (store, files) = folder(&site, BATCH_FILES + 1);
    // The first file leaves and comes back, which makes it the last.
    site.with(|workspace| {
        let text = workspace.text(files[0]);
        workspace.remove(files[0]);
        workspace.retire(&removed(&files[..1]));
        let path = workspace.vfs.file_path(files[0]).to_path_buf();
        assert_eq!(workspace.add(&path, &text), files[0]);
        workspace.usages.track(&workspace.vfs, files[0]);
    });
    let edited = files[1];
    site.before(4, move |workspace| {
        workspace.change_on_disk(edited, "// edited\n");
    });
    assert_eq!(site.persist(), None);
    assert_eq!(site.asks(), 4);
    assert_eq!(stored(&site, &store, files[2]), CONTENT);
    assert_eq!(stored(&site, &store, files[BATCH_FILES]), CONTENT);
    assert_eq!(stored(&site, &store, files[0]), NOTHING);
    assert_eq!(stored(&site, &store, edited), NOTHING, "its new text");

    // The next run has the edited file and the last one left to write, in
    // a batch each.
    assert_eq!(site.persist(), Some(()));
    assert_eq!(site.asks(), asks(2));
    assert_eq!(stored(&site, &store, files[0]), CONTENT);
    assert_eq!(stored(&site, &store, edited), CONTENT);
}

/// A file that arrives twice, in the scan and through an editor, has one
/// place. Otherwise the last three of these 512 files would come in a second
/// batch.
#[test]
fn a_file_listed_twice_is_written_once() {
    let site = MainLoop::start();
    let (_, files) = folder(&site, BATCH_FILES);
    let twice = [&files[..3], &files].concat();
    site.with(|workspace| workspace.usages.clear());
    site.shelve(&twice);
    assert_eq!(site.persist(), Some(()));
    assert_eq!(site.asks(), asks(1));
}

/// The survivors of a burst of deletions keep their order, and so does a
/// file that is tracked again while it is listed.
#[test]
fn a_burst_of_deletions_keeps_the_order_of_the_survivors() {
    let site = MainLoop::start();
    let (store, files) = folder(&site, 2 * (BATCH_FILES + 1));
    let (gone, left): (Vec<FileId>, Vec<FileId>) =
        files.iter().partition(|file| file.index() % 2 == 0);
    site.with(|workspace| {
        for &file in &gone {
            workspace.remove(file);
        }
        workspace.retire(&removed(&gone));
        workspace.usages.track(&workspace.vfs, left[0]);
    });
    let (&last, first) = left.split_last().unwrap();
    assert_eq!(first.len(), BATCH_FILES);
    site.before(4, move |workspace| {
        workspace.change_on_disk(last, "// edited\n");
    });
    let text = site.with(|workspace| workspace.text(last));
    assert_eq!(site.persist(), None, "the second batch was still to come");
    for &file in first {
        assert_eq!(stored(&site, &store, file), CONTENT);
    }
    let late = site.with(|workspace| workspace.stored(&store, last, &text));
    assert_eq!(late, NOTHING);
}
