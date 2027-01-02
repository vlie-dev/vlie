// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::class_stub::{
    ClassKind, ClassStub, KotlinClassKind, MemberKind, MemberNullability, TypeArg, TypeRef,
};
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotationValue, KotlinClassifier, KotlinContractConstant, KotlinEffectKind,
    KotlinInvocationKind, KotlinType, KotlinTypeProjection, KotlinVariance,
};
use vlie_metadata_kotlin::kotlin_builtins::{
    FragmentNames, QualifiedName, erased_type_argument, erased_type_ref, parse_fragment,
};
use vlie_metadata_kotlin::kotlin_metadata::{
    JvmNames, MAX_RESOLVED_NAME_BYTES, MetadataAnnotation, Payload, decode_payload,
    decode_proto_bytes, enrich_class_stub_with_kotlin_metadata_with_discarded,
};
use vlie_metadata_kotlin::kotlin_proto::{Ctx, Flavor, NameTable, ProtoError};

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn tag(field: u32, wire: u8, out: &mut Vec<u8>) {
    varint((u64::from(field) << 3) | u64::from(wire), out);
}

fn field_varint(field: u32, value: u64, out: &mut Vec<u8>) {
    tag(field, 0, out);
    varint(value, out);
}

fn field_sint(field: u32, value: i64, out: &mut Vec<u8>) {
    let zigzag = ((value << 1) ^ (value >> 63)) as u64;
    field_varint(field, zigzag, out);
}

fn field_bytes(field: u32, bytes: &[u8], out: &mut Vec<u8>) {
    tag(field, 2, out);
    varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn field_str(field: u32, s: &str, out: &mut Vec<u8>) {
    field_bytes(field, s.as_bytes(), out);
}

fn field_fixed32(field: u32, bits: u32, out: &mut Vec<u8>) {
    tag(field, 5, out);
    out.extend_from_slice(&bits.to_le_bytes());
}

fn field_fixed64(field: u32, bits: u64, out: &mut Vec<u8>) {
    tag(field, 1, out);
    out.extend_from_slice(&bits.to_le_bytes());
}

struct VecNames {
    strings: Vec<SmolStr>,
    classes: Vec<SmolStr>,
}

impl NameTable for VecNames {
    fn string(&self, index: u32) -> Option<SmolStr> {
        self.strings.get(index as usize).cloned()
    }

    fn class_name(&self, index: u32) -> Option<SmolStr> {
        self.classes.get(index as usize).cloned()
    }
}

#[test]
fn fragment_decodes_object_enum_root_facade_and_hidden_deprecated_filtering() {
    let strings = [
        "",
        "p",
        "Obj",
        "E",
        "A",
        "B",
        "kotlin",
        "Int",
        "String",
        "Deprecated",
        "DeprecationLevel",
        "HIDDEN",
        "level",
        "prop",
        "hiddenFn",
        "visibleFn",
        "Sub",
        "v",
    ];
    let mut string_table = Vec::new();
    for s in strings {
        field_str(1, s, &mut string_table);
    }
    let mut qnames = Vec::new();
    let add_qname = |out: &mut Vec<u8>, parent: Option<u32>, short: u32, kind: u64| {
        let mut entry = Vec::new();
        if let Some(p) = parent {
            field_varint(1, u64::from(p), &mut entry);
        }
        field_varint(2, u64::from(short), &mut entry);
        field_varint(3, kind, &mut entry);
        field_bytes(1, &entry, out);
    };
    add_qname(&mut qnames, None, 1, 1); // 0: p (PACKAGE)
    add_qname(&mut qnames, Some(0), 2, 0); // 1: p.Obj (CLASS)
    add_qname(&mut qnames, Some(0), 3, 0); // 2: p.E (CLASS)
    add_qname(&mut qnames, None, 6, 1); // 3: kotlin (PACKAGE)
    add_qname(&mut qnames, Some(3), 7, 0); // 4: kotlin.Int (CLASS)
    add_qname(&mut qnames, Some(3), 8, 0); // 5: kotlin.String (CLASS)
    add_qname(&mut qnames, Some(3), 9, 0); // 6: kotlin.Deprecated (CLASS)
    add_qname(&mut qnames, Some(3), 10, 0); // 7: kotlin.DeprecationLevel (CLASS)
    add_qname(&mut qnames, Some(0), 16, 0); // 8: p.Sub (CLASS)

    // Helper for `ProtoBuf.Type` pointing to class `id` (field 6 = class_name).
    let class_type = |class_id: u32, nullable: bool| {
        let mut ty = Vec::new();
        field_varint(6, u64::from(class_id), &mut ty);
        if nullable {
            field_varint(3, 1, &mut ty);
        }
        ty
    };
    // Helper for `@kotlin.Deprecated(level = DeprecationLevel.HIDDEN)` annotation.
    let hidden_deprecated = {
        let mut val = Vec::new();
        field_varint(1, 10, &mut val); // ENUM
        field_varint(6, 7, &mut val); // kotlin.DeprecationLevel
        field_varint(7, 11, &mut val); // HIDDEN
        let mut arg = Vec::new();
        field_varint(1, 12, &mut arg); // level
        field_bytes(2, &val, &mut arg);
        let mut ann = Vec::new();
        field_varint(1, 6, &mut ann); // kotlin.Deprecated
        field_bytes(2, &arg, &mut ann);
        ann
    };

    // Class 1: `object p.Obj` with a `var` extension property `String.prop: Int?` and sealed subclass `p.Sub`.
    let mut obj_class = Vec::new();
    // flags: visibility=PUBLIC(3<<1=6), kind=OBJECT(5<<6=320), isInner(1<<9=512)
    field_varint(1, 6 | (5 << 6) | (1 << 9), &mut obj_class);
    field_varint(3, 1, &mut obj_class); // fq_name = p.Obj
    field_varint(16, 8, &mut obj_class); // sealed_subclass_fq_name = p.Sub
    // Property `context(Int?) var String.prop: Int?` (ProtoBuf.Property: 11=flags, 2=name, 3=ret, 5=recv, 12=context_receiver)
    let mut prop_msg = Vec::new();
    // flags: PUBLIC(6) | VAR(1<<8=256) | CONST(1<<11=2048) | LATEINIT(1<<12=4096)
    field_varint(11, 6 | (1 << 8) | (1 << 11) | (1 << 12), &mut prop_msg);
    field_varint(2, 13, &mut prop_msg); // name = prop
    field_bytes(3, &class_type(4, true), &mut prop_msg); // return_type = Int?
    field_bytes(5, &class_type(5, false), &mut prop_msg); // receiver = String
    field_bytes(12, &class_type(4, true), &mut prop_msg); // context_receiver = Int?
    field_bytes(10, &prop_msg, &mut obj_class);

    // Class 2: `enum class p.E { A, B }` with `hasEnumEntries = true` and one hidden function + one visible function.
    let mut enum_class = Vec::new();
    field_varint(1, 6 | (2 << 6) | (1 << 15), &mut enum_class); // ENUM_CLASS + hasEnumEntries
    field_varint(3, 2, &mut enum_class); // p.E
    for entry_name in [4u32, 5u32] {
        let mut entry = Vec::new();
        field_varint(1, u64::from(entry_name), &mut entry);
        field_bytes(13, &entry, &mut enum_class);
    }
    let mut hidden_fn = Vec::new();
    field_varint(9, 6, &mut hidden_fn);
    field_varint(2, 14, &mut hidden_fn); // hiddenFn
    field_bytes(3, &class_type(4, false), &mut hidden_fn);
    field_bytes(150, &hidden_deprecated, &mut hidden_fn); // Builtins annotation
    field_bytes(9, &hidden_fn, &mut enum_class);

    let mut visible_fn = Vec::new();
    field_varint(9, 6, &mut visible_fn);
    field_varint(2, 15, &mut visible_fn); // visibleFn
    field_bytes(3, &class_type(4, false), &mut visible_fn);
    field_bytes(9, &visible_fn, &mut enum_class);

    // Package `p` (qname 0) with top-level function `visibleFn` and contextual `var` property `prop`.
    let mut pkg_msg = Vec::new();
    field_varint(151, 0, &mut pkg_msg); // Builtins fq_name = qname 0 ("p")
    field_bytes(3, &visible_fn, &mut pkg_msg);
    field_bytes(4, &prop_msg, &mut pkg_msg);

    let mut fragment = Vec::new();
    field_bytes(1, &string_table, &mut fragment);
    field_bytes(2, &qnames, &mut fragment);
    field_bytes(3, &pkg_msg, &mut fragment);
    field_bytes(4, &obj_class, &mut fragment);
    field_bytes(4, &enum_class, &mut fragment);

    let decoded = parse_fragment(&fragment, Flavor::Builtins, None).expect("valid fragment");
    let facade = decoded.facade.expect("package facade");
    assert_eq!(facade.fqn, "p.__BuiltinsKt");
    assert!(facade.members.iter().any(|m| m.name == "visibleFn"));
    let pkg_getter = facade
        .members
        .iter()
        .find(|m| m.name == "getProp")
        .expect("package synthesized static getter");
    assert!(matches!(
        pkg_getter.kind,
        MemberKind::Method {
            is_static: true,
            ..
        }
    ));
    assert_eq!(
        pkg_getter.param_nullability,
        vec![MemberNullability::Nullable, MemberNullability::NonNull]
    );
    let pkg_setter = facade
        .members
        .iter()
        .find(|m| m.name == "setProp")
        .expect("package synthesized static setter");
    assert!(matches!(
        pkg_setter.kind,
        MemberKind::Method {
            is_static: true,
            ..
        }
    ));
    assert_eq!(
        pkg_setter.param_nullability,
        vec![
            MemberNullability::Nullable,
            MemberNullability::NonNull,
            MemberNullability::Nullable,
        ]
    );
    let pkg_prop = facade
        .members
        .iter()
        .find(|m| {
            m.name == "prop"
                && matches!(
                    m.kind,
                    MemberKind::Property {
                        is_static: true,
                        ..
                    }
                )
        })
        .expect("package static property");
    assert_eq!(pkg_prop.nullability, MemberNullability::Nullable);

    assert_eq!(decoded.classes.len(), 2);
    let obj = &decoded.classes[0];
    assert_eq!(obj.kind, ClassKind::Object);
    assert!(obj.is_inner);
    assert_eq!(obj.permitted_subclasses, vec![TypeRef::simple("p.Sub")]);
    assert!(obj.members.iter().any(|m| m.name == "INSTANCE"));
    let getter = obj
        .members
        .iter()
        .find(|m| m.name == "getProp")
        .expect("synthesized getter");
    assert_eq!(getter.nullability, MemberNullability::Nullable);
    assert_eq!(
        getter.signature.param_types,
        vec![
            TypeRef::simple("kotlin.Int"),
            TypeRef::simple("kotlin.String")
        ]
    );
    assert_eq!(
        getter.param_nullability,
        vec![MemberNullability::Nullable, MemberNullability::NonNull]
    );
    let setter = obj
        .members
        .iter()
        .find(|m| m.name == "setProp")
        .expect("synthesized setter");
    assert_eq!(
        setter.signature.param_types,
        vec![
            TypeRef::simple("kotlin.Int"),
            TypeRef::simple("kotlin.String"),
            TypeRef::simple("kotlin.Int"),
        ]
    );
    assert_eq!(
        setter.param_nullability,
        vec![
            MemberNullability::Nullable,
            MemberNullability::NonNull,
            MemberNullability::Nullable,
        ]
    );

    // Root-package fragment (`fq_name == ""`) synthesizes `__BuiltinsKt` with no leading dot.
    let mut root_qnames = Vec::new();
    add_qname(&mut root_qnames, None, 0, 1); // 0: "" (root PACKAGE)
    add_qname(&mut root_qnames, None, 6, 1); // 1: kotlin (PACKAGE)
    add_qname(&mut root_qnames, Some(1), 7, 0); // 2: kotlin.Int (CLASS)
    let mut root_fn = Vec::new();
    field_varint(9, 6, &mut root_fn);
    field_varint(2, 15, &mut root_fn); // visibleFn
    field_bytes(3, &class_type(2, false), &mut root_fn);
    let mut root_pkg = Vec::new();
    field_varint(151, 0, &mut root_pkg); // fq_name = ""
    field_bytes(3, &root_fn, &mut root_pkg);
    let mut root_frag = Vec::new();
    field_bytes(1, &string_table, &mut root_frag);
    field_bytes(2, &root_qnames, &mut root_frag);
    field_bytes(3, &root_pkg, &mut root_frag);
    let root_decoded = parse_fragment(&root_frag, Flavor::Builtins, None).expect("root fragment");
    assert_eq!(
        root_decoded.facade.expect("root facade").fqn,
        "__BuiltinsKt"
    );
    // A non-package or non-root empty segment is still rejected (no facade).
    let mut bad_root_qnames = Vec::new();
    add_qname(&mut bad_root_qnames, None, 0, 0); // 0: "" with kind=CLASS (invalid)
    let mut bad_root_frag = Vec::new();
    field_bytes(1, &string_table, &mut bad_root_frag);
    field_bytes(2, &bad_root_qnames, &mut bad_root_frag);
    field_bytes(3, &root_pkg, &mut bad_root_frag);
    assert!(
        parse_fragment(&bad_root_frag, Flavor::Builtins, None)
            .expect("fragment with invalid empty class qname")
            .facade
            .is_none()
    );

    let enm = &decoded.classes[1];
    assert_eq!(enm.kind, ClassKind::Enum);
    assert!(
        enm.members
            .iter()
            .any(|m| m.name == "A" && m.kind == MemberKind::EnumConstant)
    );
    assert!(
        enm.members
            .iter()
            .any(|m| m.name == "B" && m.kind == MemberKind::EnumConstant)
    );
    assert!(enm.members.iter().any(|m| m.name == "entries"));
    assert!(enm.members.iter().any(|m| m.name == "visibleFn"));
    assert!(!enm.members.iter().any(|m| m.name == "hiddenFn"));

    // Also test `erased_type_ref` / `erased_type_argument` edge cases.
    let unresolved = KotlinType {
        classifier: KotlinClassifier::Unresolved,
        ..KotlinType::class("unused")
    };
    assert_eq!(erased_type_ref(&unresolved), TypeRef::simple("kotlin.Any"));
    let alias = KotlinType {
        classifier: KotlinClassifier::TypeAlias(SmolStr::new("p.Alias")),
        ..KotlinType::class("unused")
    };
    assert_eq!(erased_type_ref(&alias), TypeRef::simple("p.Alias"));
    assert_eq!(
        erased_type_argument(&KotlinTypeProjection::Star),
        TypeArg::Wildcard { bound: None }
    );
    assert_eq!(
        erased_type_argument(&KotlinTypeProjection::Type {
            variance: KotlinVariance::In,
            ty: KotlinType::class("kotlin.String"),
        }),
        TypeArg::SuperWildcard {
            bound: TypeRef::simple("kotlin.String"),
        }
    );

    // FragmentNames LOCAL kind & out-of-bounds index return None.
    let fnames = FragmentNames::with_budget(
        vec![SmolStr::new("")],
        vec![QualifiedName {
            parent: -1,
            short_name: 0,
            kind: 2,
        }],
        1024,
    );
    assert_eq!(fnames.class_name(0), None);
    assert_eq!(fnames.class_name(99), None);
}

#[test]
fn proto_decodes_annotation_values_contracts_and_skips_malformed_siblings() {
    let names = VecNames {
        strings: vec![
            SmolStr::new("fn"),
            SmolStr::new("arg"),
            SmolStr::new("hello"),
            SmolStr::new("WARN"),
            SmolStr::new("T"),
        ],
        classes: vec![
            SmolStr::new("p.Ann"),
            SmolStr::new("kotlin.String"),
            SmolStr::new("p.Level"),
            SmolStr::new("p.Nested"),
            SmolStr::new("kotlin.Unit"),
        ],
    };
    let ctx = Ctx::new(&names, Flavor::Jvm);

    // Build an annotation carrying every KotlinAnnotationValue kind (0..=12 + Unsigned).
    let mut ann_msg = Vec::new();
    field_varint(1, 0, &mut ann_msg); // p.Ann
    let add_arg = |ann: &mut Vec<u8>, val_bytes: Vec<u8>| {
        let mut arg = Vec::new();
        field_varint(1, 1, &mut arg); // name = "arg"
        field_bytes(2, &val_bytes, &mut arg);
        field_bytes(2, &arg, ann);
    };
    // Byte (omitted kind default 0), Char(1), Short(2), Int(3), Long(4), Float(5), Double(6),
    // Boolean(7), String(8), Class(9), Enum(10), Annotation(11), Array(12), Unsigned(kind=3, flags=1)
    let mut v = Vec::new();
    field_sint(2, 7, &mut v);
    add_arg(&mut ann_msg, v);

    for (kind, int_val) in [(1u64, 65i64), (2, 12), (3, 99), (4, 123456), (7, 1)] {
        let mut v = Vec::new();
        field_varint(1, kind, &mut v);
        field_sint(2, int_val, &mut v);
        add_arg(&mut ann_msg, v);
    }
    let mut vf = Vec::new();
    field_varint(1, 5, &mut vf);
    field_fixed32(3, 1.5_f32.to_bits(), &mut vf);
    add_arg(&mut ann_msg, vf);

    let mut vd = Vec::new();
    field_varint(1, 6, &mut vd);
    field_fixed64(4, 3.25_f64.to_bits(), &mut vd);
    add_arg(&mut ann_msg, vd);

    let mut vs = Vec::new();
    field_varint(1, 8, &mut vs);
    field_varint(5, 2, &mut vs); // "hello"
    add_arg(&mut ann_msg, vs);

    let mut vc = Vec::new();
    field_varint(1, 9, &mut vc);
    field_varint(6, 1, &mut vc); // kotlin.String
    field_varint(11, 2, &mut vc); // dims = 2
    add_arg(&mut ann_msg, vc);

    let mut ve = Vec::new();
    field_varint(1, 10, &mut ve);
    field_varint(6, 2, &mut ve); // p.Level
    field_varint(7, 3, &mut ve); // WARN
    add_arg(&mut ann_msg, ve);

    let mut vn = Vec::new();
    field_varint(1, 11, &mut vn);
    let mut inner_ann = Vec::new();
    field_varint(1, 3, &mut inner_ann); // p.Nested
    field_bytes(8, &inner_ann, &mut vn);
    add_arg(&mut ann_msg, vn);

    let mut va = Vec::new();
    field_varint(1, 12, &mut va);
    let mut elem = Vec::new();
    field_varint(1, 3, &mut elem);
    field_sint(2, 5, &mut elem);
    field_bytes(9, &elem, &mut va);
    add_arg(&mut ann_msg, va);

    let mut vu = Vec::new();
    field_varint(1, 3, &mut vu);
    field_sint(2, 255, &mut vu);
    field_varint(10, 1, &mut vu); // IS_UNSIGNED
    add_arg(&mut ann_msg, vu);

    // Build a Contract with CallsInPlace + ReturnsConstant + and/or/is_instance_type.
    let mut contract_msg = Vec::new();
    let mut eff1 = Vec::new();
    field_varint(1, 1, &mut eff1); // CALLS_IN_PLACE
    let mut e1_arg = Vec::new();
    field_varint(2, 1, &mut e1_arg); // value_parameter = 1
    field_bytes(2, &e1_arg, &mut eff1);
    field_varint(4, 1, &mut eff1); // EXACTLY_ONCE
    field_bytes(1, &eff1, &mut contract_msg);

    let mut eff2 = Vec::new();
    field_varint(1, 0, &mut eff2); // RETURNS_CONSTANT
    let mut c_arg = Vec::new();
    field_varint(3, 1, &mut c_arg); // FALSE
    field_bytes(2, &c_arg, &mut eff2);
    let mut conclusion = Vec::new();
    let mut is_inst_ty = Vec::new();
    field_varint(6, 1, &mut is_inst_ty); // kotlin.String
    let mut sub_expr = Vec::new();
    field_varint(1, 1 | 2, &mut sub_expr); // negated + is_null_predicate
    field_varint(2, 1, &mut sub_expr);
    field_bytes(4, &is_inst_ty, &mut sub_expr);
    field_bytes(6, &sub_expr, &mut conclusion); // and
    field_bytes(7, &sub_expr, &mut conclusion); // or
    field_bytes(3, &conclusion, &mut eff2);
    field_bytes(1, &eff2, &mut contract_msg);

    // Build Function using old_flags (field 1), name (2), return_type (3), annotations (12), and contract (32).
    let mut fn_msg = Vec::new();
    field_varint(1, 6, &mut fn_msg); // old_flags
    field_varint(2, 0, &mut fn_msg); // name = "fn"
    let mut ret_ty = Vec::new();
    field_varint(6, 4, &mut ret_ty); // kotlin.Unit
    field_bytes(3, &ret_ty, &mut fn_msg);
    field_bytes(32, &contract_msg, &mut fn_msg);
    field_bytes(12, &ann_msg, &mut fn_msg);

    let decoded = ctx.decode_function(&fn_msg).expect("valid function");
    assert_eq!(decoded.name, "fn");
    assert_eq!(decoded.annotations.len(), 1);
    let args = &decoded.annotations[0].arguments;
    assert_eq!(args.len(), 14);
    assert_eq!(args[0].1, KotlinAnnotationValue::Byte(7));
    assert_eq!(args[1].1, KotlinAnnotationValue::Char(65));
    assert_eq!(args[2].1, KotlinAnnotationValue::Short(12));
    assert_eq!(args[3].1, KotlinAnnotationValue::Int(99));
    assert_eq!(args[4].1, KotlinAnnotationValue::Long(123456));
    assert_eq!(args[5].1, KotlinAnnotationValue::Boolean(true));
    assert_eq!(args[6].1, KotlinAnnotationValue::Float(1.5_f32.to_bits()));
    assert_eq!(args[7].1, KotlinAnnotationValue::Double(3.25_f64.to_bits()));
    assert_eq!(
        args[8].1,
        KotlinAnnotationValue::String(SmolStr::new("hello"))
    );
    assert_eq!(
        args[9].1,
        KotlinAnnotationValue::Class {
            class: SmolStr::new("kotlin.String"),
            array_dimensions: 2,
        }
    );
    assert_eq!(
        args[10].1,
        KotlinAnnotationValue::Enum {
            class: SmolStr::new("p.Level"),
            entry: SmolStr::new("WARN"),
        }
    );
    assert!(matches!(args[11].1, KotlinAnnotationValue::Annotation(_)));
    assert!(matches!(args[12].1, KotlinAnnotationValue::Array(ref v) if v.len() == 1));
    assert_eq!(args[13].1, KotlinAnnotationValue::Unsigned(255));

    let contract = decoded.contract.expect("contract");
    assert_eq!(contract.effects.len(), 2);
    assert_eq!(contract.effects[0].kind, KotlinEffectKind::CallsInPlace);
    assert_eq!(
        contract.effects[0].invocation_kind,
        Some(KotlinInvocationKind::ExactlyOnce)
    );
    assert_eq!(contract.effects[1].kind, KotlinEffectKind::ReturnsConstant);
    assert_eq!(
        contract.effects[1].arguments[0].constant,
        Some(KotlinContractConstant::False)
    );
    let concl = contract.effects[1].conclusion.as_ref().expect("conclusion");
    assert_eq!(concl.and.len(), 1);
    assert_eq!(concl.or.len(), 1);
    assert!(concl.and[0].negated);
    assert!(concl.and[0].is_null_predicate);

    // Regression: invalid annotation kind with IS_UNSIGNED bit must still fail!
    let mut bad_ann = Vec::new();
    field_varint(1, 0, &mut bad_ann);
    let mut bad_val = Vec::new();
    field_varint(1, 99, &mut bad_val); // invalid kind
    field_varint(10, 1, &mut bad_val); // IS_UNSIGNED
    add_arg(&mut bad_ann, bad_val);
    let mut bad_fn = Vec::new();
    field_varint(2, 0, &mut bad_fn);
    field_bytes(3, &ret_ty, &mut bad_fn);
    field_bytes(12, &bad_ann, &mut bad_fn);
    assert!(matches!(
        ctx.decode_function(&bad_fn),
        Err(ProtoError::Missing(_))
    ));

    // Wrong wire type on known field returns WireType; unknown field returns UnknownWireType.
    let bad_known_wire = vec![(1 << 3) | 6];
    assert!(matches!(
        ctx.decode_function(&bad_known_wire),
        Err(ProtoError::WireType { field: 1, wire: 6 })
    ));
    let mut bad_unknown_wire = Vec::new();
    tag(99, 6, &mut bad_unknown_wire);
    assert!(matches!(
        ctx.decode_function(&bad_unknown_wire),
        Err(ProtoError::UnknownWireType(6))
    ));

    // Recoverable malformed sibling in Package is skipped while valid sibling survives.
    let mut pkg = Vec::new();
    field_bytes(3, &bad_fn, &mut pkg);
    field_bytes(3, &fn_msg, &mut pkg);
    let decoded_pkg = ctx.decode_package(&pkg).expect("package recovers");
    assert_eq!(decoded_pkg.functions.len(), 1);
    assert_eq!(decoded_pkg.functions[0].name, "fn");
}

#[test]
fn jvm_names_and_payload_handle_predefined_bounds_and_8_to_7_encoding() {
    // 1. Out-of-range predefined index falls back to `d2[i]` (matching kotlinc
    //    `JvmNameResolverBase`), and returns `None` only when `d2` also lacks `i`.
    let mut rec = Vec::new();
    field_varint(2, 999, &mut rec); // predefined_index out of bounds
    let mut types = Vec::new();
    field_bytes(1, &rec, &mut types);
    let pool = vec!["fallback/FromD2".to_string()];
    let names = JvmNames::parse(&types, &pool).expect("parse JvmNames");
    assert_eq!(names.string(0).as_deref(), Some("fallback/FromD2"));
    let names_empty_pool = JvmNames::parse(&types, &[]).expect("parse JvmNames");
    assert_eq!(names_empty_pool.string(0), None);

    // 2. Zero-length range record is skipped.
    let mut zero_rec = Vec::new();
    field_varint(1, 0, &mut zero_rec);
    field_str(6, "ignored", &mut zero_rec);
    let mut types_zero = Vec::new();
    field_bytes(1, &zero_rec, &mut types_zero);
    let names_zero = JvmNames::parse(&types_zero, &pool).expect("parse");
    assert_eq!(names_zero.string(0).as_deref(), Some("fallback/FromD2"));

    // 3. UTF-8 replacement growth charges budget (`'a'` 1 byte -> `'€'` 3 bytes).
    let mut rep_rec = Vec::new();
    field_str(6, "aaaa", &mut rep_rec);
    tag(5, 2, &mut rep_rec);
    let mut rep_packed = Vec::new();
    varint(u64::from('a' as u32), &mut rep_packed);
    varint(u64::from('€' as u32), &mut rep_packed);
    varint(rep_packed.len() as u64, &mut rep_rec);
    rep_rec.extend_from_slice(&rep_packed);
    let mut types_rep = Vec::new();
    field_bytes(1, &rep_rec, &mut types_rep);
    // Budget 4 accepts source ("aaaa") but rejects +8 bytes growth!
    let tight = JvmNames::parse_with_budget(&types_rep, &[], 4).expect("parse");
    assert_eq!(tight.string(0), None);
    let enough = JvmNames::parse_with_budget(&types_rep, &[], 12).expect("parse");
    assert_eq!(enough.string(0).as_deref(), Some("€€€€"));

    // 4. 8-to-7 encoding with optional `\u{FFFF}` marker and multi-element `data1`.
    let encoded_7 = vec!["\u{FFFF}B".to_string(), "\u{0001}".to_string()];
    assert_eq!(decode_proto_bytes(&encoded_7), vec![0x41]);

    // 5. `decode_payload` with k = 3 (synthetic) or k = 99 returns Nothing; k = 4 returns MultifileFacade.
    assert!(matches!(
        decode_payload(&MetadataAnnotation {
            kind: 3,
            ..Default::default()
        }),
        Ok(Payload::Nothing)
    ));
    assert!(matches!(
        decode_payload(&MetadataAnnotation {
            kind: 99,
            ..Default::default()
        }),
        Ok(Payload::Nothing)
    ));
    let mut facade_stub = ClassStub::new(SmolStr::new("p.Multi"));
    enrich_class_stub_with_kotlin_metadata_with_discarded(
        &mut facade_stub,
        MetadataAnnotation {
            kind: 4,
            version: [2, 0, 0],
            extra_int: 0x10,
            package_name: Some("p/alt".to_string()),
            data1: vec!["p/PartA".to_string(), "p/PartB".to_string()],
            ..Default::default()
        },
        &[],
    );
    let kinfo = facade_stub.kotlin_info.expect("kotlin_info");
    assert!(kinfo.is_file_facade);
    assert_eq!(kinfo.kind, KotlinClassKind::Class);
    assert_eq!(kinfo.extra_int, 0x10);
    assert_eq!(kinfo.package_name.as_deref(), Some("p.alt"));
    assert_eq!(
        kinfo.multifile_parts,
        vec![SmolStr::new("p.PartA"), SmolStr::new("p.PartB")]
    );
    assert_eq!(MAX_RESOLVED_NAME_BYTES, 64 << 20);

    // 6. `decode_payload` surfaces `NamesTooLarge` over a genuine downstream
    //    `ProtoError::Missing` error once the 64 MiB name budget is exhausted.
    let big_str = "x".repeat(16 * 1024);
    let mut big_rec = Vec::new();
    field_varint(1, 4_200, &mut big_rec); // range = 4200 indices sharing 16 KiB source (~67 MiB)
    field_str(6, &big_str, &mut big_rec);
    let mut big_types = Vec::new();
    field_bytes(1, &big_rec, &mut big_types);
    let pack_8_to_7 = |raw: &[u8]| -> String {
        let mut packed = String::from("\u{FFFF}");
        let mut acc: u32 = 0;
        let mut bits: u32 = 0;
        for &b in raw {
            acc |= u32::from(b) << bits;
            bits += 8;
            while bits >= 7 {
                let chunk = ((acc & 0x7f) + 1) & 0x7f;
                packed.push(char::from(chunk as u8));
                acc >>= 7;
                bits -= 7;
            }
        }
        if bits > 0 {
            let chunk = ((acc & 0x7f) + 1) & 0x7f;
            packed.push(char::from(chunk as u8));
        }
        packed
    };
    // Under budget: out-of-range `value_ty_id` (field 19 = 99) genuinely fails with `Missing("type")`.
    let mut under_cls = Vec::new();
    field_varint(16, 0, &mut under_cls);
    field_varint(19, 99, &mut under_cls);
    let mut under_raw = Vec::new();
    varint(big_types.len() as u64, &mut under_raw);
    under_raw.extend_from_slice(&big_types);
    under_raw.extend_from_slice(&under_cls);
    assert!(matches!(
        decode_payload(&MetadataAnnotation {
            kind: 1,
            data1: vec![pack_8_to_7(&under_raw)],
            ..Default::default()
        }),
        Err(ProtoError::Missing("type"))
    ));
    // Over 64 MiB budget: `sealed_subclass_fq_name` exhausts the budget before
    // `value_ty_id = 99` raises `Missing("type")`, and `decode_payload` surfaces `NamesTooLarge`.
    let mut big_cls = Vec::new();
    for idx in 0u64..4_150 {
        field_varint(16, idx, &mut big_cls); // sealed_subclass_fq_name charges 16 KiB each
    }
    field_varint(19, 99, &mut big_cls); // triggers genuine `ProtoError::Missing("type")` after sealed names
    let mut raw_payload = Vec::new();
    varint(big_types.len() as u64, &mut raw_payload);
    raw_payload.extend_from_slice(&big_types);
    raw_payload.extend_from_slice(&big_cls);
    assert!(matches!(
        decode_payload(&MetadataAnnotation {
            kind: 1,
            data1: vec![pack_8_to_7(&raw_payload)],
            ..Default::default()
        }),
        Err(ProtoError::NamesTooLarge)
    ));
}
