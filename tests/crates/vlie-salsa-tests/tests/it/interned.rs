// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_core::FileId;

use vlie_salsa::VlieDatabase;
use vlie_salsa::{DeclOrigin, FqName, InternedPath, JarId, Name, TypeId};

#[test]
fn interned_handles_deduplicate_by_identity() {
    let db = VlieDatabase::new();

    let n1 = Name::new(&db, SmolStr::new("foo"));
    let n2 = Name::new(&db, SmolStr::new("foo"));
    let n3 = Name::new(&db, SmolStr::new("bar"));
    assert_eq!(n1, n2);
    assert_ne!(n1, n3);
    assert_eq!(n1.text(&db), "foo");

    let p1 = InternedPath::new(&db, SmolStr::new("a/B.class"));
    let p2 = InternedPath::new(&db, SmolStr::new("a/B.class"));
    assert!(p1 == p2);
    assert_eq!(p1.path(&db), "a/B.class");

    let j_base = JarId::new(&db, SmolStr::new("lib.jar"), [1; 16], None, None);
    let j_rel17 = JarId::new(&db, SmolStr::new("lib.jar"), [1; 16], Some(17), None);
    let j_kmp = JarId::new(
        &db,
        SmolStr::new("lib.jar"),
        [1; 16],
        None,
        Some(SmolStr::new("commonMain")),
    );
    assert!(j_base != j_rel17);
    assert!(j_base != j_kmp);
    assert_eq!(j_rel17.release(&db), Some(17));
    assert_eq!(j_kmp.source_set(&db).as_deref(), Some("commonMain"));

    let fqn = FqName::from_segments("p", &["C"]);
    let t1 = TypeId::new(&db, DeclOrigin::Source(FileId::new(0)), fqn.clone());
    let t2 = TypeId::new(&db, DeclOrigin::Source(FileId::new(0)), fqn.clone());
    let t3 = TypeId::new(&db, DeclOrigin::Bytecode, fqn.clone());
    assert_eq!(t1, t2);
    assert_ne!(t1, t3);
    assert_eq!(t1.fqn(&db), fqn);
    assert_eq!(t1.fqn_ref(&db), &fqn);
    assert_eq!(t1.origin(&db), DeclOrigin::Source(FileId::new(0)));
    assert_eq!(t1.origin_ref(&db), &DeclOrigin::Source(FileId::new(0)));
}
