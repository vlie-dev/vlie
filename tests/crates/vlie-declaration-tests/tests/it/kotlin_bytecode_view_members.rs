// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Private JVM declaration view and package-name recovery probes.

use std::sync::Arc;
use vlie_binary_declarations::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};
use vlie_core::Language;
use vlie_item_tree::item_tree::Name;
use vlie_salsa::DeclOrigin;
use vlie_test_mocks::TestDb;

use vlie_declaration_index::TypeDecl;

#[test]
fn bytecode_jvm_view_excludes_kotlin_only_members() {
    let db = TestDb::new();
    let mut stub = ClassStub::new("pkg.C".into());
    stub.kotlin_info = Some(KotlinClassInfo::default());
    stub.members.push(MemberStub {
        name: "old".into(),
        kotlin_only: true,
        ..Default::default()
    });
    stub.members.push(MemberStub {
        name: "current".into(),
        ..Default::default()
    });
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "pkg/C.class".into(),
        },
    ));
    assert_eq!(decl.members(db.db()).len(), 2);
    assert!(
        decl.members_named_in(db.db(), Language::Java, &Name::new("old"))
            .is_empty()
    );
    assert_eq!(
        decl.members_named_in(db.db(), Language::Kotlin, &Name::new("old"))
            .len(),
        1
    );
    assert_eq!(
        decl.members_named_in(db.db(), Language::Java, &Name::new("current"))
            .len(),
        1
    );
    assert!(
        decl.members_named_in(db.db(), Language::Kotlin, &Name::new("current"))
            .is_empty()
    );
    let java = decl.with_jvm_view();
    assert_eq!(java.members(db.db()).len(), 1);
    assert_eq!(java.members(db.db())[0].member_index, 1);
    assert!(java.member(db.db(), 0).is_none());
    assert_eq!(java.member(db.db(), 1).unwrap().name, Name::new("current"));
    assert!(Arc::ptr_eq(&java, &decl.with_jvm_view()));
}

/// The facade package member query retains structural methods that an
/// ambiguous metadata reconciliation left unmatched, but no forwarder.
#[test]
fn ambiguous_kotlin_facade_package_names_keep_recovery_candidates() {
    let mut stub = ClassStub::new("p.FKt".into());
    stub.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        ..KotlinClassInfo::default()
    });
    stub.members = ["call", "call", "forwarder"]
        .into_iter()
        .map(|name| MemberStub {
            name: name.into(),
            kind: MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            ..MemberStub::default()
        })
        .collect();
    stub.ambiguous_kotlin_function_members = vec![0, 1];
    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "p/FKt.class".into(),
        },
    );
    let db = TestDb::new();
    let members = decl.members(db.db());
    assert_eq!(decl.kotlin_package_member_name(&members[0]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[1]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[2]), None);
}
