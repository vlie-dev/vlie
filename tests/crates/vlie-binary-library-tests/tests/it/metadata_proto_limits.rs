// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_metadata_kotlin::kotlin_proto::{
    Ctx, DecodeLimits, Flavor, NameTable, ProtoError, legacy_member_flags,
};

struct Names(Vec<&'static str>);

impl NameTable for Names {
    fn string(&self, index: u32) -> Option<SmolStr> {
        self.0.get(index as usize).map(|s| SmolStr::new(*s))
    }
    fn class_name(&self, index: u32) -> Option<SmolStr> {
        self.string(index)
    }
}

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn field_varint(field: u32, v: u64, out: &mut Vec<u8>) {
    varint(u64::from(field) << 3, out);
    varint(v, out);
}

fn field_msg(field: u32, msg: &[u8], out: &mut Vec<u8>) {
    varint((u64::from(field) << 3) | 2, out);
    varint(msg.len() as u64, out);
    out.extend_from_slice(msg);
}

#[test]
fn metadata_member_budget_exhaustion_fails_the_container() {
    let names = Names(vec!["p.C"]);
    let ctx = Ctx::with_limits(
        &names,
        Flavor::Jvm,
        DecodeLimits {
            types: 0,
            ..DecodeLimits::default()
        },
    );
    let mut class = Vec::new();
    field_msg(9, &[16, 0, 26, 2, 48, 0], &mut class);
    assert!(matches!(
        ctx.decode_class(&class),
        Err(ProtoError::TooManyTypes)
    ));

    let mut package = Vec::new();
    field_msg(30, &[10, 2, 48, 0], &mut package);
    field_msg(3, &[16, 0, 56, 0], &mut package);
    let ctx = Ctx::with_limits(
        &names,
        Flavor::Klib,
        DecodeLimits {
            type_table_bytes: 0,
            ..DecodeLimits::default()
        },
    );
    assert!(matches!(
        ctx.decode_package(&package),
        Err(ProtoError::TypeTableTooLarge)
    ));

    // A fragment's class uses its own type table, whose first type
    // names itself as its outer type. A class limit must also reach
    // both built-ins and klib fragment readers.
    let mut class = Vec::new();
    field_msg(30, &[10, 2, 88, 0], &mut class);
    field_msg(9, &[16, 0, 56, 0], &mut class);
    let mut fragment = Vec::new();
    field_msg(4, &class, &mut fragment);
    for flavor in [Flavor::Klib, Flavor::Builtins] {
        assert!(matches!(
            vlie_metadata_kotlin::kotlin_builtins::parse_fragment(&fragment, flavor, None),
            Err(ProtoError::TooDeep)
        ));
    }
}

#[test]
fn metadata_nested_scopes_share_inherited_tables() {
    let names = Names(vec!["T", "U"]);
    let outer = Ctx::new(&names, Flavor::Jvm)
        .with_tables(Some(&[10, 2, 56, 0]), Some(&[10, 0]))
        .unwrap();
    let (outer, _) = outer.enter_type_params(&[&[8, 0, 16, 0]]).unwrap();
    let (inner, _) = outer.enter_type_params(&[&[8, 0, 16, 1]]).unwrap();
    assert_eq!(outer.type_parameter_name(0).unwrap(), "T");
    assert_eq!(inner.type_parameter_name(0).unwrap(), "U");
    assert_eq!(
        inner.type_messages().as_ptr(),
        outer.type_messages().as_ptr()
    );
    assert_eq!(
        inner.hidden_api_versions().as_ptr(),
        outer.hidden_api_versions().as_ptr()
    );
}

/// A class whose `function` field (9) arrives as a varint, as a package
/// payload read as a class would, fails rather than misreading offsets.
#[test]
fn a_wire_type_mismatch_is_an_error() {
    struct NoNames;
    impl NameTable for NoNames {
        fn string(&self, _: u32) -> Option<SmolStr> {
            None
        }
        fn class_name(&self, _: u32) -> Option<SmolStr> {
            None
        }
    }
    let mut class = Vec::new();
    field_varint(9, 3, &mut class);
    let ctx = Ctx::new(&NoNames, Flavor::Jvm);
    assert!(matches!(
        ctx.decode_class(&class),
        Err(ProtoError::WireType { .. })
    ));
}

#[test]
fn shared_type_references_have_a_total_expansion_limit() {
    let names = Names(vec!["a.B"]);
    let mut table = Vec::new();
    field_msg(1, &[0x30, 0], &mut table);
    // Each entry refers to its predecessor twice, well below MAX_DEPTH.
    for i in 0..16 {
        let mut ty = Vec::new();
        field_varint(11, i, &mut ty);
        field_varint(14, i, &mut ty);
        field_msg(1, &ty, &mut table);
    }
    let ctx = Ctx::new(&names, Flavor::Jvm)
        .with_tables(Some(&table), None)
        .unwrap();
    assert!(matches!(ctx.type_at(16, 0), Err(ProtoError::TooManyTypes)));
    let mut next = Vec::new();
    field_varint(2, 0, &mut next);
    field_msg(3, &[0x30, 0], &mut next);
    assert!(matches!(
        ctx.decode_function(&next),
        Err(ProtoError::TooManyTypes)
    ));
    assert!(Ctx::new(&names, Flavor::Jvm).decode_function(&next).is_ok());
}

/// The default `ProtoBuf.Property` flags, `old_flags = 2054`, are a
/// public final `val` with a getter (`518`).
#[test]
fn old_property_flags_convert_to_the_new_layout() {
    assert_eq!(legacy_member_flags(2054), 518);
    assert_eq!(legacy_member_flags(6), 6);
}
