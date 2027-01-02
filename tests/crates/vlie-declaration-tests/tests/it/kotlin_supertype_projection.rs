// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin metadata type decoding, supertype erasure recovery,
//! and nullness/function-type lowering.

use vlie_binary_declarations::kotlin_model::{KotlinType, KotlinTypeProjection, KotlinVariance};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;

use std::sync::Arc;
use vlie_declaration_index::{TypeDecl, decl_provider::kotlin_types::*};
use vlie_declaration_types::SupertypeTypeArg;

#[test]
fn nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw() {
    use vlie_binary_declarations::{TypeArg, TypeRef};
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut list = KotlinType::class("kotlin.collections.List");
    list.arguments
        .push(invariant(KotlinType::class("kotlin.Nothing")));
    let mut map = KotlinType::class("kotlin.collections.Map");
    map.arguments = vec![
        invariant(KotlinType::class("kotlin.String")),
        invariant(list.clone()),
    ];
    let mut array = KotlinType::class("kotlin.Array");
    array.arguments.push(invariant(map));
    let raw_jvm_list = TypeRef::simple("java.util.List");
    let jvm_string = TypeArg::Type(TypeRef::simple("java.lang.String"));
    let jvm_map = TypeRef::generic(
        "java.util.Map",
        vec![
            jvm_string.clone(),
            TypeArg::Wildcard {
                bound: Some(raw_jvm_list.clone()),
            },
        ],
    );
    let recovered_list = TypeRef::generic(
        "java.util.List",
        vec![TypeArg::Type(TypeRef::simple("kotlin.Nothing"))],
    );
    let recovered = TypeRef::generic(
        "java.util.Map",
        vec![
            jvm_string,
            TypeArg::Wildcard {
                bound: Some(recovered_list.clone()),
            },
        ],
    );
    assert_eq!(
        restore_erased_type(&TypeRef::array(jvm_map, 1), &array),
        Some(TypeRef::array(recovered, 1)),
    );
    assert_eq!(restore_erased_type(&recovered_list, &list), None);
    list.is_raw = true;
    assert_eq!(restore_erased_type(&raw_jvm_list, &list), None);
    assert_eq!(
        restore_erased_argument(
            &TypeArg::Wildcard { bound: None },
            &KotlinTypeProjection::Star
        ),
        None,
    );
    let mut outer = KotlinType::class("p.Outer");
    outer
        .arguments
        .push(invariant(KotlinType::class("kotlin.Nothing")));
    let mut middle = KotlinType::class("p.Outer$Middle");
    middle.outer = Some(Box::new(outer));
    let mut inner = KotlinType::class("p.Outer$Middle$Inner");
    inner.outer = Some(Box::new(middle));
    let outer = TypeRef::generic(
        "p.Outer",
        vec![TypeArg::Type(TypeRef::simple("kotlin.Nothing"))],
    );
    let middle = TypeRef::inner("p.Outer$Middle", vec![], Some(outer));
    let expected = TypeRef::inner("p.Outer$Middle$Inner", vec![], Some(middle));
    assert_eq!(
        restore_erased_type(&TypeRef::simple("p.Outer$Middle$Inner"), &inner),
        Some(expected.clone()),
    );
    assert_eq!(
        vlie_metadata_kotlin::kotlin_metadata_stub_type_ref(&inner),
        expected
    );
}

#[test]
fn compiler_nested_supertype_arguments_differ_by_language_view() {
    let fixture = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../diagnostics/kotlin/11-call-application/JupyterErasedSupertype_Use.kt"
    ));
    let (_, classfile) = fixture
        .split_once("// ===== file: classfiles/binary/Bad.class =====\n")
        .expect("the compiler-produced nested erasure class");
    let hex: String = classfile
        .split("// ===== file:")
        .next()
        .expect("hexadecimal class file")
        .split_whitespace()
        .collect();
    let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
    assert!(
        remainder.is_empty(),
        "the fixture contains complete hexadecimal bytes"
    );
    let bytes: Vec<u8> = pairs
        .iter()
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("hexadecimal"), 16).expect("byte")
        })
        .collect();
    let stub = vlie_class_file::parse_class_from_bytes(&bytes).expect("compiler class file");
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package binary; open class NestedResult<T>");
    fixture.add_java("package java.util; public interface List<T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let superclass =
        vlie_declaration_index::resolve_type_id(db, "binary", "NestedResult").expect("superclass");
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "binary/Bad.class".into(),
        },
    ));
    let kotlin = decl.supertype_type_args(db, superclass);
    let [
        SupertypeTypeArg::Stated {
            ty,
            nullable: false,
        },
    ] = kotlin.as_ref()
    else {
        panic!("a declared nested list: {kotlin:?}");
    };
    let SupertypeTypeArg::Concrete(_, args, _) = ty.as_ref() else {
        panic!("a concrete list: {ty:?}");
    };
    let [
        SupertypeTypeArg::Stated {
            ty,
            nullable: false,
        },
    ] = args.as_ref()
    else {
        panic!("the erased Nothing argument must be restored: {args:?}");
    };
    assert!(
        matches!(ty.as_ref(), SupertypeTypeArg::Concrete(base, _, _) if base.fqn_ref(db) == &FqName::from_segments("kotlin", &["Nothing"]))
    );
    let java = decl.with_jvm_view().supertype_type_args(db, superclass);
    let [SupertypeTypeArg::Stated { ty, .. }] = java.as_ref() else {
        panic!("the JVM nested list: {java:?}");
    };
    assert!(matches!(ty.as_ref(), SupertypeTypeArg::Concrete(_, args, _) if args.is_empty()));
}

/// A class file writes `Supplier<List<String>>` for the Kotlin supertype
/// `Supplier<List<String?>>`, and only the metadata has the `?`.
#[test]
fn metadata_states_the_nullness_a_class_file_leaves_out() {
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, name: &str| {
        let fqn = FqName::new(package.into(), Box::new([name.into()]));
        TypeId::new(db, DeclOrigin::Bytecode, fqn)
    };
    let string = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
    let list = |argument| {
        SupertypeTypeArg::Concrete(class("java.util", "List"), Arc::from([argument]), None)
    };
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut nullable = KotlinType::class("kotlin.String");
    nullable.nullable = true;
    let mut written = KotlinType::class("kotlin.collections.List");
    written.arguments = vec![invariant(nullable.clone())];

    assert_eq!(
        state_nullness(db, list(string.clone()), &invariant(written)),
        list(string.clone().stated(true)).stated(false)
    );
    nullable.flexible_upper_bound = Some(Box::new(nullable.clone()));
    assert_eq!(
        state_nullness(db, string.clone(), &invariant(nullable)),
        string,
        "a platform type states no nullness"
    );
}

#[test]
fn metadata_recovers_suspend_extension_function_in_supertype_argument() {
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, name: &str| {
        let fqn = FqName::new(package.into(), Box::new([name.into()]));
        TypeId::new(db, DeclOrigin::Bytecode, fqn)
    };
    let box_arg = SupertypeTypeArg::Concrete(class("p", "Box"), Arc::from([]), None);
    let int_arg = SupertypeTypeArg::Concrete(class("java.lang", "Integer"), Arc::from([]), None);
    let str_arg = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
    let obj_arg = SupertypeTypeArg::Concrete(class("java.lang", "Object"), Arc::from([]), None);
    let cont_arg = SupertypeTypeArg::Concrete(
        class("kotlin.coroutines", "Continuation"),
        Arc::from([SupertypeTypeArg::Super(Arc::new(str_arg.clone()))]),
        None,
    );
    let jvm_fn = SupertypeTypeArg::Concrete(
        class("kotlin.jvm.functions", "Function3"),
        Arc::from([
            SupertypeTypeArg::Super(Arc::new(box_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(int_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(cont_arg)),
            SupertypeTypeArg::Extends(Arc::new(obj_arg)),
        ]),
        None,
    );

    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut written = KotlinType::class("kotlin.Function2");
    written.suspend = true;
    written
        .annotations
        .push(vlie_binary_declarations::kotlin_model::KotlinAnnotation {
            class: "kotlin.ExtensionFunctionType".into(),
            arguments: Vec::new(),
        });
    written.arguments = vec![
        invariant(KotlinType::class("p.Box")),
        invariant(KotlinType::class("kotlin.Int")),
        invariant(KotlinType::class("kotlin.String")),
    ];

    assert_eq!(
        state_nullness(db, jvm_fn, &invariant(written)),
        SupertypeTypeArg::Function {
            receiver: Some(Arc::new(box_arg.stated(false))),
            params: Arc::from([int_arg.stated(false)]),
            ret: Arc::new(str_arg.stated(false)),
            suspend: true,
        }
        .stated(false)
    );
}

#[test]
fn declared_supertype_matches_map_entry_without_false_dollar_collision() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };

    let mut entry = KotlinType::class("kotlin.collections.Map$Entry");
    entry.arguments = vec![
        invariant(KotlinType::class("kotlin.String")),
        invariant(KotlinType::class("kotlin.Int")),
    ];
    let mut mut_entry = KotlinType::class("kotlin.collections.MutableMap$MutableEntry");
    mut_entry.arguments = vec![
        invariant(KotlinType::class("kotlin.String")),
        invariant(KotlinType::class("kotlin.Long")),
    ];
    let literal_dollar = KotlinType::class("p.Outer$Helper");

    let mut stub = vlie_binary_declarations::ClassStub::new("p.MyEntry".into());
    stub.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo {
        supertypes: vec![entry.clone(), literal_dollar.clone()],
        ..vlie_binary_declarations::KotlinClassInfo::default()
    });
    assert_eq!(
        declared_supertype(&stub, "java.util.Map$Entry"),
        Some(&entry)
    );
    assert_eq!(
        declared_supertype(&stub, "java.util.Map.Entry"),
        Some(&entry)
    );
    assert_eq!(
        declared_supertype(&stub, "p.Outer$Helper"),
        Some(&literal_dollar)
    );
    // Unmapped literal `$` must not collide with a dotted class name.
    assert_eq!(declared_supertype(&stub, "p.Outer.Helper"), None);

    let mut mut_stub = vlie_binary_declarations::ClassStub::new("p.MyMutableEntry".into());
    mut_stub.kotlin_info = Some(vlie_binary_declarations::KotlinClassInfo {
        supertypes: vec![mut_entry.clone()],
        ..vlie_binary_declarations::KotlinClassInfo::default()
    });
    assert_eq!(
        declared_supertype(&mut_stub, "java.util.Map$Entry"),
        Some(&mut_entry)
    );
}
