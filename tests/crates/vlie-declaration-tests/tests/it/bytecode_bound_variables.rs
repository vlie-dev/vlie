// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode class-file, JAR archive, and Kotlin metadata tests for
//! bytecode-backed declaration providers.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinType, KotlinTypeProjection, KotlinVariance,
    KotlinVisibility,
};
use vlie_binary_declarations::{ClassStub, KotlinClassInfo, TypeParam, TypeRef as StubTypeRef};
use vlie_library_index::ClassLocation;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;

use vlie_item_tree::item_tree::{Nullability, TypeRef, Visibility};

use vlie_declaration_index::TypeDecl;
use vlie_declaration_index::decl_provider::kotlin_types;
use vlie_declaration_types::SupertypeTypeArg;
use vlie_declaration_types::kotlin_metadata_type_ref;

#[test]
fn kotlin_metadata_type_ref_decodes_context_function_type_params() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut fn_ty = KotlinType::class("kotlin.Function3");
    fn_ty.annotations.push(KotlinAnnotation {
        class: "kotlin.ContextFunctionTypeParams".into(),
        arguments: vec![("count".into(), KotlinAnnotationValue::Int(1))],
    });
    fn_ty.annotations.push(KotlinAnnotation {
        class: "kotlin.ExtensionFunctionType".into(),
        arguments: Vec::new(),
    });
    fn_ty.arguments = vec![
        invariant(KotlinType::class("p.Ctx")),
        invariant(KotlinType::class("p.Recv")),
        invariant(KotlinType::class("kotlin.Int")),
        invariant(KotlinType::class("kotlin.String")),
    ];

    let TypeRef::Function {
        context,
        receiver,
        params,
        ret,
        suspend,
        nullable,
    } = kotlin_metadata_type_ref(&fn_ty)
    else {
        panic!("expected TypeRef::Function");
    };
    assert!(!suspend);
    assert_eq!(nullable, Nullability::NotNull);
    assert_eq!(
        context.as_ref(),
        &[kotlin_metadata_type_ref(&KotlinType::class("p.Ctx"))]
    );
    assert_eq!(
        receiver.as_deref(),
        Some(&kotlin_metadata_type_ref(&KotlinType::class("p.Recv")))
    );
    assert_eq!(
        params.as_ref(),
        &[kotlin_metadata_type_ref(&KotlinType::class("kotlin.Int"))]
    );
    assert_eq!(
        *ret,
        kotlin_metadata_type_ref(&KotlinType::class("kotlin.String"))
    );

    // Supertype lowering also drains context parameters before taking the receiver.
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, name: &str| {
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &[name]),
        )
    };
    let ctx_arg = SupertypeTypeArg::Concrete(class("p", "Ctx"), Arc::from([]), None);
    let recv_arg = SupertypeTypeArg::Concrete(class("p", "Recv"), Arc::from([]), None);
    let int_arg = SupertypeTypeArg::Concrete(class("java.lang", "Integer"), Arc::from([]), None);
    let str_arg = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
    let jvm_fn = SupertypeTypeArg::Concrete(
        class("kotlin.jvm.functions", "Function3"),
        Arc::from([
            SupertypeTypeArg::Super(Arc::new(ctx_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(recv_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(int_arg.clone())),
            SupertypeTypeArg::Extends(Arc::new(str_arg.clone())),
        ]),
        None,
    );
    assert_eq!(
        kotlin_types::state_nullness(db, jvm_fn, &invariant(fn_ty)),
        SupertypeTypeArg::Function {
            receiver: Some(Arc::new(recv_arg.stated(false))),
            params: Arc::from([ctx_arg.stated(false), int_arg.stated(false)]),
            ret: Arc::new(str_arg.stated(false)),
            suspend: false,
        }
        .stated(false)
    );
}

#[test]
fn bytecode_type_param_bound_vars_is_linear_and_cached() {
    const P: usize = 64;
    let db = TestDb::new();
    let mut stub = ClassStub::new("p.Chain".into());
    stub.type_params = (0..P)
        .map(|i| TypeParam {
            name: SmolStr::new(format!("T{i}")),
            bounds: if i == 0 {
                vec![StubTypeRef::Single("java.lang.Object".into())]
            } else {
                vec![StubTypeRef::TypeVariable(SmolStr::new(format!(
                    "T{}",
                    i - 1
                )))]
            },
        })
        .collect();
    stub.kotlin_info = Some(KotlinClassInfo {
        container: 1,
        visibility: KotlinVisibility::Internal,
        ..KotlinClassInfo::default()
    });
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Chain.class".into(),
        },
    ));

    vlie_declaration_index::decl_provider::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db.db(), i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    let first_pass = vlie_declaration_index::decl_provider::bound_var_work();
    assert!(
        first_pass > 0 && first_pass <= 4 * P,
        "expected linear O(P + B) work <= {}, got {first_pass}",
        4 * P
    );

    vlie_declaration_index::decl_provider::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db.db(), i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    assert_eq!(
        vlie_declaration_index::decl_provider::bound_var_work(),
        0,
        "second pass must hit the cached table with zero work"
    );

    // Derived JVM view shares the cached table with zero additional work.
    let jvm = decl.with_jvm_view();
    assert_eq!(
        &*jvm.type_param_bound_vars(db.db(), P - 1),
        &[(P - 2) as u16]
    );
    assert_eq!(vlie_declaration_index::decl_provider::bound_var_work(), 0);
}

#[test]
fn bytecode_kotlin_class_visibility_differs_from_jvm_view() {
    let db = TestDb::new();
    let db = db.db();

    let make = |fqn: &str, jvm_vis: vlie_binary_declarations::Visibility, info: KotlinClassInfo| {
        let mut stub = ClassStub::new(fqn.into());
        stub.visibility = jvm_vis;
        stub.kotlin_info = Some(info);
        Arc::new(TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            ClassLocation {
                jar_index: 0,
                class_path: format!("{}.class", fqn.replace('.', "/")).into(),
            },
        ))
    };

    // Compiled Kotlin `internal` class: ACC_PUBLIC in bytecode, Internal in metadata.
    let internal = make(
        "p.InternalBox",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 1,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(internal.visibility(db), Visibility::Internal);
    assert_eq!(internal.with_jvm_view().visibility(db), Visibility::Public);

    // Compiled Kotlin top-level `private` class: package-private in bytecode, Private in metadata.
    let top_private = make(
        "p.PrivateBox",
        vlie_binary_declarations::Visibility::Package,
        KotlinClassInfo {
            container: 1,
            visibility: KotlinVisibility::Private,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(top_private.visibility(db), Visibility::Private);
    assert_eq!(
        top_private.with_jvm_view().visibility(db),
        Visibility::PackagePrivate
    );

    // Synthetic class (`k = 3`) carries no class-level visibility and keeps `stub.visibility`.
    let synthetic = make(
        "p.Synth$1",
        vlie_binary_declarations::Visibility::Package,
        KotlinClassInfo {
            container: 3,
            visibility: KotlinVisibility::Public,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(synthetic.visibility(db), Visibility::PackagePrivate);
    assert_eq!(
        synthetic.with_jvm_view().visibility(db),
        Visibility::PackagePrivate
    );

    // File facade (`k = 2`) keeps `stub.visibility`.
    let facade = make(
        "p.FileKt",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 2,
            is_file_facade: true,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(facade.visibility(db), Visibility::Public);
    assert_eq!(facade.with_jvm_view().visibility(db), Visibility::Public);

    // Undecoded metadata keeps `stub.visibility`.
    let undecoded = make(
        "p.Undecoded",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 1,
            metadata_undecoded: true,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(undecoded.visibility(db), Visibility::Public);
    assert_eq!(undecoded.with_jvm_view().visibility(db), Visibility::Public);
}
