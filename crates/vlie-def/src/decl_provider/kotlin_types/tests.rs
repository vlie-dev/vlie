// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin metadata type decoding, supertype erasure recovery,
//! and nullness/function-type lowering.

use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_stubs::kotlin_model::{KotlinClassifier, KotlinType, KotlinTypeProjection, KotlinVariance};

use super::*;

#[test]
fn nested_supertype_arguments_restore_recursively_but_raw_java_types_remain_raw() {
    use vlie_stubs::{TypeArg, TypeRef};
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
    assert_eq!(vlie_stubs::kotlin_metadata_stub_type_ref(&inner), expected);
}

#[test]
fn compiler_nested_supertype_arguments_differ_by_language_view() {
    let fixture = include_str!(
        "../../../../../tests/diagnostics/kotlin/11-call-application/JupyterErasedSupertype_Use.kt"
    );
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
    let stub = vlie_stubs::parse_class_from_bytes(&bytes).expect("compiler class file");
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package binary; open class NestedResult<T>");
    fixture.add_java("package java.util; public interface List<T> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let superclass = crate::resolve_type_id(db, "binary", "NestedResult").expect("superclass");
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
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

#[test]
fn lowered_suspend_metadata_recovers_result_and_omits_continuation() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
    continuation
        .arguments
        .push(invariant(KotlinType::class("kotlin.String")));
    let mut any = KotlinType::class("kotlin.Any");
    any.nullable = true;
    let mut function = KotlinType::class("kotlin.Function1");
    function.suspend = true;
    function.arguments = vec![invariant(continuation), invariant(any)];
    let TypeRef::Function {
        params,
        ret,
        suspend,
        ..
    } = declared(&function)
    else {
        panic!("function")
    };
    assert!(suspend);
    assert!(params.is_empty());
    assert_eq!(*ret, declared(&KotlinType::class("kotlin.String")));
}

#[test]
fn nested_metadata_retains_nullable_arguments() {
    let mut list = KotlinType::class("kotlin.collections.List");
    let mut value = KotlinType::class("kotlin.String");
    value.nullable = true;
    list.arguments.push(KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty: value,
    });
    let TypeRef::Named { type_args, .. } = declared(&list) else {
        panic!("list")
    };
    assert!(matches!(
        type_args[0],
        TypeRef::Named {
            nullable: Nullability::Nullable,
            ..
        }
    ));
}

/// A `suspend` function type that gives another one, as kotlinc writes
/// it, converts each level once: at two conversions a level, this depth
/// would never end.
#[test]
fn a_nested_suspend_type_is_converted_once_per_level() {
    const DEPTH: usize = 64;
    let argument = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut ty = KotlinType::class("kotlin.Int");
    for _ in 0..DEPTH {
        let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
        continuation.arguments = vec![argument(ty)];
        ty = KotlinType::class("kotlin.Function1");
        ty.suspend = true;
        ty.arguments = vec![
            argument(continuation),
            argument(KotlinType::class("kotlin.Any")),
        ];
    }
    let mut declared = declared(&ty);
    for _ in 0..DEPTH {
        let TypeRef::Function {
            params,
            ret,
            suspend: true,
            ..
        } = declared
        else {
            panic!("a suspend function type: {declared:?}");
        };
        assert!(params.is_empty());
        declared = *ret;
    }
    assert!(matches!(declared, TypeRef::Named { name, .. } if name.as_str() == "Int"));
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
        .push(vlie_stubs::kotlin_model::KotlinAnnotation {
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
fn raw_class_id_preserves_literal_interior_dollar_and_outer_arguments() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };

    // Top-level class with literal interior `$`: `p/Foo$Bar`.
    let mut top = KotlinType::class("p.Foo$Bar");
    top.raw_class_id = Some("p/Foo$Bar".into());
    match declared(&top) {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p"]
            );
            assert_eq!(name.as_str(), "Foo$Bar");
        }
        other => panic!("expected Named, got {other:?}"),
    }

    // Nested class where both outer and inner contain literal `$`, with outer type args.
    let mut outer = KotlinType::class("p.Outer$1");
    outer.raw_class_id = Some("p/Outer$1".into());
    outer
        .arguments
        .push(invariant(KotlinType::class("kotlin.Int")));
    let mut inner = KotlinType::class("p.Outer$1$Inner$2");
    inner.raw_class_id = Some("p/Outer$1.Inner$2".into());
    inner
        .arguments
        .push(invariant(KotlinType::class("kotlin.String")));
    inner.outer = Some(Box::new(outer));
    match declared(&inner) {
        TypeRef::Named {
            qualifier,
            name,
            qualifier_args,
            type_args,
            ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p", "Outer$1"]
            );
            assert_eq!(name.as_str(), "Inner$2");
            assert_eq!(qualifier_args.len(), 2);
            assert!(qualifier_args[0].is_empty());
            assert_eq!(qualifier_args[1].len(), 1);
            assert!(matches!(
                &qualifier_args[1][0],
                TypeRef::Named { name, .. } if name.as_str() == "Int"
            ));
            assert_eq!(type_args.len(), 1);
            assert!(matches!(
                &type_args[0],
                TypeRef::Named { name, .. } if name.as_str() == "String"
            ));
        }
        other => panic!("expected Named, got {other:?}"),
    }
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

    let mut stub = vlie_stubs::ClassStub::new("p.MyEntry".into());
    stub.kotlin_info = Some(vlie_stubs::KotlinClassInfo {
        supertypes: vec![entry.clone(), literal_dollar.clone()],
        ..vlie_stubs::KotlinClassInfo::default()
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

    let mut mut_stub = vlie_stubs::ClassStub::new("p.MyMutableEntry".into());
    mut_stub.kotlin_info = Some(vlie_stubs::KotlinClassInfo {
        supertypes: vec![mut_entry.clone()],
        ..vlie_stubs::KotlinClassInfo::default()
    });
    assert_eq!(
        declared_supertype(&mut_stub, "java.util.Map$Entry"),
        Some(&mut_entry)
    );
    // Ensure `KotlinClassifier` import stays exercised if needed.
    assert!(matches!(entry.classifier, KotlinClassifier::Class(_)));
}
