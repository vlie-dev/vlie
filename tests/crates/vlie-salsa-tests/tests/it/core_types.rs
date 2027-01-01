// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_salsa::{
    Annotated, BodyOwner, DeclOrigin, FileId, FqName, InnerClass, InnerMember, InnerStep,
};

#[test]
fn fq_name_display_omits_leading_dot_for_default_package() {
    assert_eq!(FqName::from_segments("", &["Foo"]).display(), "Foo");
    assert_eq!(
        FqName::from_segments("", &["Outer", "Inner"]).display(),
        "Outer.Inner"
    );
    assert_eq!(
        FqName::from_segments("java.util", &["Map", "Entry"]).display(),
        "java.util.Map.Entry"
    );
    assert_eq!(
        FqName::from_segments("java.lang", &[]).display(),
        "java.lang"
    );
    assert_eq!(FqName::empty().display(), "");
}

#[test]
fn fq_name_handles_long_segments_and_decl_origin_distinguishes_variants() {
    let long_pkg = "com.example.very_long_package_name_exceeding_inline_cap";
    let long_cls = "VeryLongClassNameExceedingTwentyThreeBytes";
    let fqn = FqName::from_segments(long_pkg, &[long_cls, "Nested"]);
    assert_eq!(fqn.package, long_pkg);
    assert_eq!(fqn.class_path.len(), 2);
    assert_eq!(fqn.display(), format!("{long_pkg}.{long_cls}.Nested"));
    assert_eq!(
        FqName::new(SmolStr::new(long_pkg), fqn.class_path.clone()),
        fqn
    );

    let f0 = FileId::new(0);
    let anon = DeclOrigin::Anonymous {
        file: f0,
        top_level: Some(0),
        nesting: Box::new([1]),
        owner: BodyOwner::Member(0),
        inner: Box::new([InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        }]),
        anon_index: 0,
    };
    let local = DeclOrigin::Local {
        file: f0,
        top_level: Some(0),
        nesting: Box::new([1]),
        owner: BodyOwner::Annotations(Annotated::Package),
        inner: Box::new([]),
        local_index: 0,
    };
    assert_ne!(anon, local);
    assert_ne!(DeclOrigin::Bytecode, DeclOrigin::Error);
}
