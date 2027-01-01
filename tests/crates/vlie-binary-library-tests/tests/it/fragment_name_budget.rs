// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_metadata_kotlin::kotlin_builtins::{
    FragmentNames, MAX_QUALIFIED_NAME_BYTES, QualifiedName,
};
use vlie_metadata_kotlin::kotlin_proto::NameTable;

#[test]
fn metadata_shared_qualified_names_resolve_once() {
    let names = FragmentNames::with_budget(
        vec!["a".repeat(256).into()],
        vec![
            QualifiedName {
                parent: -1,
                short_name: 0,
                kind: 1,
            },
            QualifiedName {
                parent: 0,
                short_name: 0,
                kind: 0,
            },
            QualifiedName {
                parent: 1,
                short_name: 0,
                kind: 0,
            },
        ],
        256 + 513,
    );
    let first = names.class_name(1).unwrap();
    let second = names.class_name(1).unwrap();
    assert_eq!(first.as_ptr(), second.as_ptr());
    assert_eq!(names.resolved_bytes(), 256 + 513);
    assert_eq!(names.class_name(2), None);
    assert_eq!(names.class_name(1), Some(first));
}

#[test]
fn fragment_names_preserve_raw_class_id_for_literal_dollar() {
    let strings = vec![
        SmolStr::new("p"),
        SmolStr::new("q"),
        SmolStr::new("Outer"),
        SmolStr::new("Inner"),
        SmolStr::new("Outer$1"),
        SmolStr::new("Inner$2"),
    ];
    let qnames = vec![
        QualifiedName {
            parent: -1,
            short_name: 0,
            kind: 1,
        }, // 0: p
        QualifiedName {
            parent: 0,
            short_name: 1,
            kind: 1,
        }, // 1: p/q
        QualifiedName {
            parent: 1,
            short_name: 2,
            kind: 0,
        }, // 2: p/q/Outer
        QualifiedName {
            parent: 2,
            short_name: 3,
            kind: 0,
        }, // 3: p/q/Outer.Inner
        QualifiedName {
            parent: 1,
            short_name: 4,
            kind: 0,
        }, // 4: p/q/Outer$1
        QualifiedName {
            parent: 4,
            short_name: 5,
            kind: 0,
        }, // 5: p/q/Outer$1.Inner$2
    ];
    let names =
        FragmentNames::with_budget(strings.clone(), qnames.clone(), MAX_QUALIFIED_NAME_BYTES);
    assert_eq!(names.class_name(3).as_deref(), Some("p.q.Outer$Inner"));
    assert_eq!(names.raw_class_name(3), None);
    assert_eq!(names.class_name(4).as_deref(), Some("p.q.Outer$1"));
    assert_eq!(names.raw_class_name(4).as_deref(), Some("p/q/Outer$1"));
    let bytes = names.resolved_bytes();
    assert_eq!(names.raw_class_name(4).as_deref(), Some("p/q/Outer$1"));
    assert_eq!(names.resolved_bytes(), bytes);
    assert_eq!(names.class_name(5).as_deref(), Some("p.q.Outer$1$Inner$2"));
    assert_eq!(
        names.raw_class_name(5).as_deref(),
        Some("p/q/Outer$1.Inner$2")
    );

    // A binary spelling alone fits, but the raw ID must fit too.
    let names = FragmentNames::with_budget(strings, qnames, bytes + "p.q.Outer$1$Inner$2".len());
    assert_eq!(names.class_name(3).as_deref(), Some("p.q.Outer$Inner"));
    assert_eq!(names.class_name(4).as_deref(), Some("p.q.Outer$1"));
    assert_eq!(names.resolved_bytes(), bytes);
    assert_eq!(names.class_name(5), None);
    assert_eq!(names.raw_class_name(5), None);
}
