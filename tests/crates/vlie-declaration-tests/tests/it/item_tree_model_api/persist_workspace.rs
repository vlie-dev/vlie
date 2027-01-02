// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which store a workspace opens for its model and toolchain.

use std::path::{Path, PathBuf};

use vlie_item_tree::persist::directory_for_model;

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("root")).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// An empty file at `name`, or one with `text`.
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn directory(&self, model: u64, jdk: Option<&Path>, stdlib: Option<&Path>) -> PathBuf {
        directory_for_model(&self.path("root"), &self.path("cache"), model, jdk, stdlib)
    }
}

/// Everything a stored value depends on besides its file names a store of
/// its own, all of them in the directory of the repository.
#[test]
fn a_model_or_toolchain_has_a_store_of_its_own() {
    let fixture = Fixture::new();
    fixture.file("jdk/release", "JAVA_VERSION=\"25.0.1\"\n");
    let jdk = fixture.file("jdk/lib/deep/modules", "");
    let stdlib = fixture.file("kotlin-stdlib.jar", "1");
    let stores = [
        fixture.directory(1, None, None),
        fixture.directory(2, None, None),
        fixture.directory(1, Some(&jdk), None),
        fixture.directory(1, None, Some(&stdlib)),
        fixture.directory(1, Some(&jdk), Some(&stdlib)),
    ];
    for (index, store) in stores.iter().enumerate() {
        assert!(!stores[..index].contains(store), "{index}");
        assert_eq!(store.parent(), stores[0].parent(), "{index}");
        assert!(store.starts_with(fixture.path("cache")), "{index}");
    }
    assert_eq!(
        fixture.directory(1, Some(&jdk), Some(&stdlib)),
        stores[4],
        "one input gives one store"
    );
}

/// A file with no `release` file above it is in no JDK, and a library that
/// can't be read has no content, so neither names a toolchain.
#[test]
fn a_toolchain_that_cannot_be_read_is_none() {
    let fixture = Fixture::new();
    let none = fixture.directory(1, None, None);
    let loose = fixture.file("loose/lib/modules", "");
    assert_eq!(fixture.directory(1, Some(&loose), None), none);
    std::fs::create_dir(fixture.path("loose/release")).unwrap();
    assert_eq!(
        fixture.directory(1, Some(&loose), None),
        none,
        "a directory is no release file"
    );
    let missing = fixture.path("missing.jar");
    assert_eq!(fixture.directory(1, None, Some(&missing)), none);
    assert_eq!(fixture.directory(1, Some(&missing), None), none);
}

/// The nearest `release` file is the JDK's, as a JRE inside an old JDK has
/// one of its own.
#[test]
fn the_nearest_release_file_names_the_jdk() {
    let fixture = Fixture::new();
    fixture.file("jdk/release", "JAVA_VERSION=\"8.0.1\"\n");
    let lib = fixture.file("jdk/jre/lib/rt.jar", "");
    let outer = fixture.directory(1, Some(&lib), None);
    fixture.file("jdk/jre/release", "JAVA_VERSION=\"8.0.2\"\n");
    assert_ne!(fixture.directory(1, Some(&lib), None), outer);
}

/// The same captured model in different repositories selects a different
/// repository directory.
#[test]
fn a_captured_model_selects_the_store_of_its_repository() {
    let fixture = Fixture::new();
    let [root, cache] = ["root", "cache"].map(|name| fixture.path(name));
    let store = directory_for_model(&root, &cache, 1, None, None);
    assert_eq!(store, directory_for_model(&root, &cache, 1, None, None));
    assert!(store.starts_with(&cache));
    let other = fixture.path("other");
    std::fs::create_dir(&other).unwrap();
    assert_ne!(
        store.parent(),
        directory_for_model(&other, &cache, 1, None, None).parent()
    );
}
