// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared IDE fixtures for archive classpaths and Java/Kotlin snippets.

use std::path::PathBuf;

use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

/// Sample Java source exercising annotation element values across
/// navigation, hover, rename, and reference tests.
pub const ELEMENT_VALUES: &str = "package q;\n\
    @interface A { Class<?> x() default Object.class; int y() default 0; E z() default E.V; }\n\
    enum E { V, W }\n\
    class Outer { static class Inner { static final int K = 1; } }\n\
    class C {}\n\
    @A(z = E.W)\n\
    class U {\n  @A(x = C.class) int f;\n  \
    @A(y = Outer.Inner.K) void m(@A(y = Outer.Inner.K) int p) {}\n}";

/// Path of a binary library fixture, shared by classpath and compilation inputs.
pub fn fixture(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

/// Put the slice of the standard library and the archive of top-level
/// declarations on the classpath of `db`.
///
/// # Panics
/// If a fixture archive cannot be read.
pub fn use_fixture_archives(db: &mut TestDb) {
    use_archives(
        db,
        ["stdlib-slice.jar", "kotlin-callables.jar"].map(fixture),
    );
}

/// Put the archives at `paths` on the classpath of `db`.
///
/// # Panics
/// If a fixture archive cannot be read.
pub fn use_archives(db: &mut TestDb, paths: impl IntoIterator<Item = PathBuf>) {
    let entry = |path: PathBuf| {
        let hash = vlie_runtime::hash_classpath_entry_cached(&path)
            .expect("invariant: test fixture archive is readable");
        JarEntry::new(path, *hash.as_bytes())
    };
    let jars: Vec<JarEntry> = paths.into_iter().map(entry).collect();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
}
