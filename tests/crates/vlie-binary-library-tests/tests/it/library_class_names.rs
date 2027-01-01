// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_library_index::library_class_name;

#[test]
fn a_class_name_leaves_out_what_no_source_names() {
    let name = library_class_name("p.Outer$Inner").unwrap();
    assert_eq!(
        library_class_name("p$kg.Outer$Outer").unwrap().fqn,
        "p$kg.Outer.Outer"
    );
    assert!(library_class_name("p.Outer$$Inner").is_none());
    assert_eq!(name.fqn, "p.Outer.Inner");
    assert_eq!(name.simple, "Inner");
    assert_eq!(name.package, "p");
    assert!(!name.facade);
    assert!(library_class_name("p.Outer$1").is_none());
    assert!(library_class_name("p.Outer$Inner$2").is_none());
    assert!(library_class_name("p.package-info").is_none());
    assert!(library_class_name("sun.misc.Unsafe").is_none());
    assert!(library_class_name("module-info").is_none());
    assert!(library_class_name("p.FileKt").unwrap().facade);
    assert!(!library_class_name("Kt").unwrap().facade);
    assert_eq!(library_class_name("Top").unwrap().fqn, "Top");
}
