// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_symbol_queries::symbol::*;

#[test]
fn library_usage_keys_distinguish_jvm_and_metadata_overloads() {
    let member = |name: &str, descriptor: &str| vlie_binary_declarations::MemberStub {
        name: name.into(),
        jvm_descriptor: descriptor.into(),
        ..Default::default()
    };
    let choose = |arg: &str| vlie_binary_declarations::MemberStub {
        signature: vlie_binary_declarations::MemberSignature {
            param_types: vec![vlie_binary_declarations::TypeRef::generic(
                "kotlin.collections.List",
                vec![vlie_binary_declarations::TypeArg::Type(
                    vlie_binary_declarations::TypeRef::Single(arg.into()),
                )],
            )],
            return_type: Some(vlie_binary_declarations::TypeRef::Single(
                "kotlin.Int".into(),
            )),
            ..Default::default()
        },
        ..member("choose", "")
    };
    let stub = vlie_binary_declarations::ClassStub {
        fqn: "p.OverloadsKt".into(),
        members: vec![
            member("hit-pBEZErg", "(I)I"),
            member("hit-gwq2Ob4", "(I)I"),
            choose("kotlin.Int"),
            choose("kotlin.String"),
            member("unique", ""),
        ],
        ..Default::default()
    };
    let id = |index, archive: &str| {
        let (key, usage) = library_key::keys(&stub, "p/OverloadsKt", index).unwrap();
        SymbolId {
            key,
            usage,
            archive: Some(archive.into()),
        }
    };
    assert_eq!(id(0, "0a1b").index_key(), "p/OverloadsKt#hit-pBEZErg:(I)I");
    assert_ne!(id(0, "0a1b").index_key(), id(1, "0a1b").index_key());
    assert_eq!(id(0, "0a1b").index_key(), id(0, "0b1c").index_key());
    assert_ne!(id(2, "0a1b").index_key(), id(3, "0a1b").index_key());
    assert_ne!(id(2, "0a1b").index_key(), id(2, "0b1c").index_key());
    assert_eq!(id(4, "0a1b").index_key(), id(4, "0b1c").index_key());
}
