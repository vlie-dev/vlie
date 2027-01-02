// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constants Kotlin reads from a class file.

use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, KotlinClassifier, KotlinMemberInfo, KotlinModifiers, KotlinProperty,
    KotlinPropertyRole,
};
use vlie_binary_declarations::{
    ClassStub, ConstantValue, KotlinClassKind, MemberStub, TypeRef as StubRef,
};
use vlie_declaration_index::type_decl;
use vlie_salsa::TestDb;
use vlie_type_model::constant::{Constant, UnsignedType};

use super::{
    Library, class_id, field, kotlin_property, kotlin_stub, kt, method, property_kind,
    property_member, stub,
};

/// `const val <name>: <ty>`, whose value sits in the JVM field `desc` types.
fn const_property(name: &str, ty: &str, desc: &str) -> KotlinProperty {
    let mut property = kotlin_property(name, kt(ty));
    property.modifiers = KotlinModifiers::CONST;
    property.jvm.field = Some(JvmMemberSignature {
        name: name.into(),
        desc: desc.into(),
    });
    property
}

fn static_field(name: &str, ty: &str, desc: &str) -> MemberStub {
    MemberStub {
        jvm_descriptor: desc.into(),
        ..field(name, StubRef::simple(ty), true)
    }
}

/// A class with the static field `V` and the `const val V` it holds.
fn const_holder(
    kotlin: &str,
    java: &str,
    value: ConstantValue,
    edit: fn(&mut KotlinProperty),
) -> ClassStub {
    let mut property = const_property("V", kotlin, "");
    edit(&mut property);
    let mut stub = kotlin_stub("p.HolderKt", |info| {
        info.container = 2;
        info.is_file_facade = true;
    });
    let mut constant = field("V", StubRef::simple(java), true);
    constant.kotlin_info = Some(KotlinMemberInfo::PropertyPart {
        property: "V".into(),
        role: KotlinPropertyRole::BackingField,
    });
    let mut member = property_member(property, Some("V"));
    member.kind = property_kind(true, Some("V"));
    stub.members = vec![constant, member];
    stub.field_constants = vec![("V".into(), value)];
    stub
}

#[test]
fn a_const_property_takes_its_value_from_the_field_and_its_type_from_metadata() {
    let unsigned = |ty: UnsignedType, bits| Some(Constant::Unsigned(ty.from_bits(bits)));
    let keep: fn(&mut KotlinProperty) = |_| {};
    let not_const: fn(&mut KotlinProperty) = |p| p.modifiers = KotlinModifiers(0);
    let type_parameter: fn(&mut KotlinProperty) = |p| {
        p.return_type.classifier = KotlinClassifier::TypeParameter {
            id: 0,
            name: "T".into(),
        };
    };
    let int = ConstantValue::Int;
    let cases = [
        ("kotlin.Int", "int", int(-1), keep, Some(Constant::Int(-1))),
        (
            "kotlin.UInt",
            "int",
            int(-1),
            keep,
            unsigned(UnsignedType::Int, 0xFFFF_FFFF),
        ),
        (
            "kotlin.UByte",
            "byte",
            int(-1),
            keep,
            unsigned(UnsignedType::Byte, 0xFF),
        ),
        (
            "kotlin.UShort",
            "short",
            int(-2),
            keep,
            unsigned(UnsignedType::Short, 0xFFFE),
        ),
        (
            "kotlin.ULong",
            "long",
            ConstantValue::Long(-1),
            keep,
            unsigned(UnsignedType::Long, u64::MAX),
        ),
        // The field's JVM type has to be the one the unsigned class holds.
        ("kotlin.UInt", "long", ConstantValue::Long(1), keep, None),
        ("kotlin.ULong", "int", int(1), keep, None),
        // A class outside `kotlin` of an unsigned name is no unsigned type.
        ("p.UInt", "int", int(-1), keep, Some(Constant::Int(-1))),
        (
            "kotlin.Int",
            "int",
            int(3),
            type_parameter,
            Some(Constant::Int(3)),
        ),
        // `val V = 3` has a `ConstantValue` too, and isn't a constant.
        ("kotlin.Int", "int", int(3), not_const, None),
    ];
    for (kotlin, java, value, edit, expected) in cases {
        let library = Library::one(vec![const_holder(kotlin, java, value.clone(), edit)]);
        let db = library.db();
        let owner = class_id(db, "p", &["HolderKt"]);
        let decl = type_decl(db, owner);
        for index in [0, 1] {
            assert_eq!(
                decl.kotlin_member_constant(db, library.kotlin, owner, index),
                expected,
                "{kotlin} in a field of {java} = {value:?}, member {index}"
            );
        }
        assert_eq!(
            decl.kotlin_member_constant(db, library.kotlin, owner, 2),
            None
        );
    }
}

#[test]
fn a_backing_field_needs_its_property_and_a_property_its_field() {
    let constant = |edit: fn(&mut ClassStub), index| {
        let mut stub = const_holder("kotlin.Int", "int", ConstantValue::Int(3), |_| {});
        edit(&mut stub);
        let library = Library::one(vec![stub]);
        let db = library.db();
        let owner = class_id(db, "p", &["HolderKt"]);
        type_decl(db, owner).kotlin_member_constant(db, library.kotlin, owner, index)
    };
    assert_eq!(constant(|_| {}, 0), Some(Constant::Int(3)));
    assert_eq!(constant(|s| s.members.truncate(1), 0), None, "no property");
    assert_eq!(
        constant(|s| s.members[1].kotlin_info = None, 0),
        None,
        "a property without its metadata"
    );
    assert_eq!(
        constant(|s| s.members[0].name = "other".into(), 1),
        None,
        "no field of the name"
    );
    assert_eq!(
        constant(|s| s.field_constants.clear(), 1),
        None,
        "a field without a value"
    );
}

/// `class C { companion object { const val MAX: UInt = 7u } }`, whose value
/// sits in a static field of `C`.
fn with_companion(edit: impl FnOnce(&mut ClassStub, &mut ClassStub)) -> [ClassStub; 2] {
    let mut outer = kotlin_stub("p.C", |info| {
        info.companion_object_name = Some("Companion".into());
    });
    outer.members = vec![static_field("MAX", "int", "I")];
    outer.field_constants = vec![("MAX".into(), ConstantValue::Int(7))];
    let mut companion = kotlin_stub("p.C$Companion", |info| {
        info.kind = KotlinClassKind::CompanionObject;
    });
    companion.enclosing_class = Some("p.C".into());
    companion.member_class_name = Some("Companion".into());
    companion.members = vec![property_member(
        const_property("MAX", "kotlin.UInt", "I"),
        None,
    )];
    edit(&mut outer, &mut companion);
    [outer, companion]
}

/// What a Kotlin file reads at the companion's property and at the field of
/// the class around it.
fn companion_constants(library: &Library) -> [Option<Constant>; 2] {
    let db = library.db();
    [&["C", "Companion"][..], &["C"]].map(|path| {
        let owner = class_id(db, "p", path);
        type_decl(db, owner).kotlin_member_constant(db, library.kotlin, owner, 0)
    })
}

#[test]
fn a_companion_constant_is_a_static_field_of_the_class_around_it() {
    let seven = Some(Constant::Unsigned(UnsignedType::Int.from_bits(7)));
    let raw = Some(Constant::Int(7));
    let read = |edit: fn(&mut ClassStub, &mut ClassStub)| {
        companion_constants(&Library::one(with_companion(edit).into()))
    };
    assert_eq!(read(|_, _| {}), [seven.clone(), seven]);

    // The field of another type is a declaration of its own.
    assert_eq!(
        read(|outer, _| outer.members[0].jvm_descriptor = "J".into()),
        [None, raw.clone()]
    );
    assert_eq!(
        read(|outer, _| outer.members[0] = MemberStub {
            jvm_descriptor: "I".into(),
            ..field("MAX", StubRef::simple("int"), false)
        }),
        [None, raw.clone()],
        "an instance field holds no companion constant"
    );
    // The metadata names another companion, so this class isn't it.
    let renamed: fn(&mut ClassStub, &mut ClassStub) = |outer, _| {
        let info = outer.kotlin_info.as_mut().expect("metadata");
        info.companion_object_name = Some("Named".into());
    };
    assert_eq!(read(renamed), [None, raw.clone()]);
    let plain_object: fn(&mut ClassStub, &mut ClassStub) = |_, companion| {
        let info = companion.kotlin_info.as_mut().expect("metadata");
        info.kind = KotlinClassKind::Object;
    };
    assert_eq!(read(plain_object), [None, raw.clone()]);
    let java_outer: fn(&mut ClassStub, &mut ClassStub) = |outer, _| outer.kotlin_info = None;
    assert_eq!(read(java_outer), [None, raw.clone()]);
    let no_field: fn(&mut ClassStub, &mut ClassStub) = |_, companion| {
        let Some(KotlinMemberInfo::Property(property)) = &mut companion.members[0].kotlin_info
        else {
            panic!("the companion holds a property");
        };
        property.jvm.field = None;
    };
    assert_eq!(read(no_field), [None, raw.clone()]);

    let [outer, companion] = with_companion(|_, _| {});
    assert_eq!(
        companion_constants(&Library::new(vec![vec![outer], vec![companion]])),
        [None, raw],
        "two archives don't make one class"
    );
}

/// The part `FacadeKt__PartKt` of a file compiled with `@JvmMultifileClass`,
/// and its facade with the static field.
fn multifile(facade_container: u8) -> [ClassStub; 2] {
    let mut facade = kotlin_stub("p.FacadeKt", |info| info.container = facade_container);
    facade.members = vec![static_field("MAX", "int", "I")];
    facade.field_constants = vec![("MAX".into(), ConstantValue::Int(7))];
    let mut part = kotlin_stub("p.FacadeKt__PartKt", |info| {
        info.container = 5;
        info.multifile_facade = Some("p.FacadeKt".into());
        info.is_file_facade = true;
    });
    part.members = vec![property_member(
        const_property("MAX", "kotlin.Int", "I"),
        None,
    )];
    [facade, part]
}

#[test]
fn a_multifile_part_reads_its_constant_from_the_facade_of_its_archive() {
    let constant = |library: &Library| {
        let db = library.db();
        let owner = class_id(db, "p", &["FacadeKt__PartKt"]);
        type_decl(db, owner).kotlin_member_constant(db, library.kotlin, owner, 0)
    };
    let seven = Some(Constant::Int(7));
    assert_eq!(constant(&Library::one(multifile(4).into())), seven);
    assert_eq!(
        constant(&Library::one(multifile(2).into())),
        None,
        "an ordinary file class is no facade"
    );
    let [facade, part] = multifile(4);
    assert_eq!(
        constant(&Library::new(vec![vec![facade], vec![part.clone()]])),
        None,
        "two archives don't make one file"
    );
    assert_eq!(constant(&Library::one(vec![part])), None, "no facade");
    let [facade, mut plain] = multifile(4);
    plain.kotlin_info.as_mut().expect("metadata").container = 2;
    assert_eq!(constant(&Library::one(vec![facade, plain])), None);
}

#[test]
fn a_java_constant_needs_no_metadata_and_source_has_none_here() {
    let mut java = stub("p.Java");
    java.members = vec![
        static_field("S", "java.lang.String", "Ljava/lang/String;"),
        field("i", StubRef::simple("int"), false),
        static_field("plain", "int", "I"),
        method("run"),
    ];
    java.field_constants = vec![
        ("S".into(), ConstantValue::String("text".into())),
        ("i".into(), ConstantValue::Int(5)),
        ("run".into(), ConstantValue::Int(6)),
    ];
    let library = Library::one(vec![java]);
    let db = library.db();
    let owner = class_id(db, "p", &["Java"]);
    let decl = type_decl(db, owner);
    let values: Vec<_> = (0..5)
        .map(|index| decl.kotlin_member_constant(db, library.java, owner, index))
        .collect();
    assert_eq!(
        values,
        [
            Some(Constant::String("text".into())),
            Some(Constant::Int(5)),
            None,
            None,
            None
        ]
    );

    let mut source = TestDb::new();
    let (_, file) = source.add_java("class A { static final int V = 1; }");
    source.seal_workspace();
    let db = source.db();
    let decl = super::source_decl(db, "", "A");
    assert_eq!(
        decl.kotlin_member_constant(db, file, class_id(db, "", &["A"]), 0),
        None
    );
}
