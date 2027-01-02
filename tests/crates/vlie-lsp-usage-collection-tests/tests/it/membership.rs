// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which files each workspace store covers, as a write-back stores them, and
//! where the latest collection stands.

use std::sync::Arc;

use vlie_core::FileId;
use vlie_lsp_usage_collection::{Collection, Collector, UsageStore};
use vlie_store::Table;
use vlie_test_mocks::usages::MockUsageStore;
use vlie_vfs::FileLanguage;
use vlie_workspace::ChangeSummary;

use crate::support::{MainLoop, removed};

fn rejected(files: &[FileId]) -> ChangeSummary {
    ChangeSummary {
        rejected: files.to_vec(),
        ..ChangeSummary::default()
    }
}

/// Three files, in a store for the folder and one for a folder above it.
fn two_stores(site: &MainLoop) -> ([FileId; 3], [Arc<MockUsageStore>; 2]) {
    let root = site.root().to_path_buf();
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    site.with(|workspace| {
        let files = ["A", "B", "C"].map(|name| {
            let path = src.join(format!("{name}.java"));
            workspace.add(&path, &format!("class {name} {{}}"))
        });
        let stores =
            [&root, &src].map(|folder| workspace.shelve_in(&root.join(".store"), folder, &files));
        (files, stores)
    })
}

#[test]
fn a_file_joins_every_store_above_it_and_no_other() {
    let site = MainLoop::start();
    let root = site.root().to_path_buf();
    site.with(|workspace| {
        let stores = ["", "app", "app/src", "ap", "app/test"].map(|folder| {
            let folder = root.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            workspace.shelve_in(&root.join(".store"), &folder, &[])
        });
        let inside = workspace.add(&root.join("app/src/A.java"), "class A {}");
        let beside = workspace.add(&root.join("apps/B.java"), "class B {}");
        let outside = workspace.add(&root.with_extension("other").join("C.java"), "class C {}");
        let files = [inside, beside, outside];
        for file in files {
            workspace.usages.track(&workspace.vfs, file);
        }
        assert_eq!(
            workspace.covered(&stores, &files),
            [
                vec![inside, beside],
                vec![inside],
                vec![inside],
                vec![],
                vec![]
            ]
        );
    });
}

/// A watcher and an editor can name one folder by different links.
#[cfg(unix)]
#[test]
fn a_store_opened_through_a_link_covers_the_files_of_the_folder() {
    let site = MainLoop::start();
    let real = site.root().join("real");
    let link = site.root().join("link");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    std::fs::write(real.join("A.java"), "class A {}").unwrap();
    site.with(|workspace| {
        let store = workspace.shelve(&link, &[]);
        let direct = workspace.add(&real.join("A.java"), "class A {}");
        let linked = workspace.add(&link.join("B.java"), "class B {}");
        for file in [direct, linked] {
            workspace.usages.track(&workspace.vfs, file);
        }
        let files = [direct, linked];
        assert_eq!(workspace.covered(&[store], &files), [files]);
    });
}

#[test]
fn a_retired_file_that_comes_back_is_covered_again() {
    let site = MainLoop::start();
    let (files, stores) = two_stores(&site);
    let [a, b, c] = files;
    site.with(|workspace| {
        assert_eq!(workspace.covered(&stores, &files), [files; 2]);
        workspace.remove(c);
        workspace.retire(&removed(&[c]));
        assert_eq!(workspace.covered(&stores, &files), [[a, b]; 2]);
        workspace.usages.track(&workspace.vfs, c);
        assert_eq!(workspace.covered(&stores, &files), [files; 2]);
    });
}

/// Files come and go for the whole life of a session, in bursts when a
/// branch changes.
#[test]
fn a_burst_of_deletions_leaves_the_survivors() {
    let site = MainLoop::start();
    let root = site.root().to_path_buf();
    site.with(|workspace| {
        let files: Vec<FileId> = (0..1_000)
            .map(|n| {
                let path = root.join(format!("F{n}.java"));
                workspace.vfs.intern_file(&path, FileLanguage::Java)
            })
            .collect();
        let stores = [workspace.shelve(&root, &files)];
        let left: Vec<FileId> = files.iter().copied().skip(7).step_by(100).collect();
        let gone: Vec<FileId> = files
            .iter()
            .copied()
            .filter(|file| !left.contains(file))
            .collect();
        assert_eq!((left.len(), gone.len()), (10, 990));
        workspace.retire(&removed(&gone));
        assert_eq!(
            workspace.covered(&stores, &files),
            std::slice::from_ref(&left)
        );
        workspace.retire(&removed(&left));
        assert!(workspace.covered(&stores, &files)[0].is_empty());
    });
}

/// A deletion on disk reaches a file an editor holds or that is back
/// already, which the workspace still has.
#[test]
fn only_a_file_that_is_gone_from_disk_database_and_editor_retires() {
    let site = MainLoop::start();
    let (files, stores) = two_stores(&site);
    let [a, b, c] = files;
    site.with(|workspace| {
        workspace.open(a);
        for file in [a, b] {
            workspace.remove(file);
        }
        workspace.retire(&ChangeSummary::default());
        let all = workspace.covered(&stores, &files);
        assert_eq!(all, [files; 2], "nothing left");
        let change = removed(&[a, b, c, FileId::new(9_999)]);
        workspace.retire(&change);
        let open = workspace.covered(&stores, &files);
        assert_eq!(open, [[a, c]; 2], "`C` is live, `A` open");

        assert!(workspace.vfs.remove_overlay(a).is_ok());
        workspace.retire(&change);
        let closed = workspace.covered(&stores, &files);
        assert_eq!(closed, [[c]; 2], "`A` closed");
    });
}

/// A rejected arrival names the file on disk, and each compilation that
/// reads it has a view of its own.
#[test]
fn a_rejected_arrival_retires_every_view_that_is_gone() {
    let site = MainLoop::start();
    let ([a, b, c], stores) = two_stores(&site);
    site.with(|workspace| {
        let gone = workspace.add_view(a, "class A {}");
        let live = workspace.add_view(a, "class A {}");
        for view in [gone, live] {
            workspace.usages.track(&workspace.vfs, view);
        }
        let files = [a, b, c, gone, live];
        assert_eq!(workspace.covered(&stores, &files), [files; 2]);
        for file in [a, gone] {
            workspace.remove(file);
        }
        workspace.retire(&rejected(&[a]));
        assert_eq!(workspace.covered(&stores, &files), [[b, c, live]; 2]);
    });
}

/// A reload indexes the workspace again, and the collection that runs then
/// is of files that have other IDs now.
#[test]
fn clearing_forgets_the_stores_and_the_running_collection() {
    let site = MainLoop::start();
    site.with(|workspace| assert!(!workspace.usages.has_stores()));
    let (files, stores) = two_stores(&site);
    site.with(|workspace| {
        let usages = &mut workspace.usages;
        assert!(usages.has_stores());
        usages.begin();
        usages.clear();
        assert!(!usages.has_stores());
        assert_eq!(usages.collection(), Collection::Idle);
        assert_eq!(
            workspace.covered(&stores, &files),
            [[], []] as [[FileId; 0]; 2]
        );
    });
}

/// The store port forwards page-release hints without losing stored entries.
#[test]
fn a_store_reads_on_after_its_pages_are_released() {
    let site = MainLoop::start();
    let store = site.shelve(&[]);
    let value = vec![7; 1 << 16];
    store.put_raw(Table::BodyCost, b"key".to_vec(), value.clone());
    site.with(|workspace| workspace.usages.release_pages());
    assert_eq!(store.release_pages_count(), 1);
    assert_eq!(
        store.get_raw(Table::BodyCost, b"key").as_deref(),
        Some(value.as_slice())
    );
}

/// An edit asks for fresh counts after the pause, whether or not a
/// collection runs, and only the latest collection delivers (REQ-3988).
#[test]
fn an_edit_outdates_the_running_collection() {
    use Collection::{Idle, Pending, Running};
    type Step = fn(&mut Collector);
    let (begin, edited, finished): (Step, Step, Step) =
        (Collector::begin, Collector::edited, Collector::finished);
    let cases: [(&str, &[Step], Collection); 9] = [
        ("new", &[], Idle),
        ("started", &[begin], Running),
        ("delivered", &[begin, finished], Idle),
        ("edited at rest", &[edited], Pending),
        ("edited twice", &[edited, edited], Pending),
        ("edited while running", &[begin, edited], Pending),
        ("edited, then paused", &[edited, begin], Running),
        (
            "edited after the delivery",
            &[begin, finished, edited],
            Pending,
        ),
        ("cleared while pending", &[edited, Collector::clear], Idle),
    ];
    for (case, steps, expected) in cases {
        let mut usages = Collector::default();
        for step in steps {
            step(&mut usages);
        }
        assert_eq!(usages.collection(), expected, "{case}");
        assert_eq!(usages.is_running(), expected == Running, "{case}");
        assert_eq!(usages.is_pending(), expected == Pending, "{case}");
    }
}

/// A folder can be created after its store is opened.
#[test]
fn a_store_covers_the_files_of_a_folder_created_later() {
    let site = MainLoop::start();
    let folder = site.root().join("later");
    let store = site.shelve(&[]);
    site.with(|workspace| {
        workspace.usages.clear();
        workspace.usages.add_usage_store(
            &folder,
            Arc::clone(&store) as Arc<dyn UsageStore>,
            Vec::new(),
        );
        std::fs::create_dir(&folder).unwrap();
        let file = workspace.add(&folder.join("A.java"), "class A {}");
        workspace.usages.track(&workspace.vfs, file);
        assert_eq!(workspace.covered(&[store], &[file]), [[file]]);
    });
}
