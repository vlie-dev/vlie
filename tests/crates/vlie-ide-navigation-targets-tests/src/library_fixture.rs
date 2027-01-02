// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::{ClasspathInput, JarEntry, LibrarySources, SourceFile, TestDb};
use vlie_test_mocks::{MemoryBinaryArchiveReader, MemoryLibrarySourceReader, abstract_class};

pub(super) fn without_sources(db: &mut TestDb) {
    let classpath = ClasspathInput::builder(Vec::<JarEntry>::new().into())
        .library_sources(Some(LibrarySources::new(Arc::new(
            MemoryLibrarySourceReader::new(),
        ))))
        .new(db.db());
    db.db_mut().set_classpath(classpath);
}

pub(super) fn box_fixture(source: &str) -> (TestDb, SourceFile) {
    let class = abstract_class(
        "p/Box",
        "Box.java",
        &[
            ("put", "(Ljava/lang/String;I)V"),
            ("take", "(Ljava/util/function/Supplier;Ljava/lang/Object;)V"),
            ("take", "(Ljava/lang/String;Ljava/lang/Object;)V"),
            ("<init>", "(Ljava/lang/String;I)V"),
        ],
    );
    let mut reader = MemoryBinaryArchiveReader::default();
    let jar = reader.insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)]);
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    without_sources(&mut db);
    reader.install(db.db_mut(), vec![jar]);
    (db, file)
}
