// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::classpath::{
    ACC_PUBLIC, ACC_STATIC, ACC_VARARGS, ClassFileBuilder, ClassSpec, FieldSpec, MethodSpec,
    install_memory_classpath,
};

use super::*;

// ============================================================================
// method_type_param_names
// ============================================================================

#[test]
fn method_type_param_names_covers_java_methods_constructors_and_non_callables() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Host<C> {\n\
             int field;\n\
             static {}\n\
             class Nested {}\n\
             Host() {}\n\
             <X, Y extends Number> Host(X x, Y y) {}\n\
             void plain() {}\n\
             <A> void single(A a) {}\n\
             <K, V extends Number & CharSequence> void multi(K k, V v) {}\n\
         }\n\
         enum Color { RED }\n",
    );
    let db = tdb.db();
    let view = view_of(db, file);
    let host = class_id(db, view, "p", "Host");
    let color = class_id(db, view, "p", "Color");

    let field_idx = member_index(db, view, host, "field");
    let plain_idx = member_index(db, view, host, "plain");
    let single_idx = member_index(db, view, host, "single");
    let multi_idx = member_index(db, view, host, "multi");
    let ctors = ctor_indices(db, view, host);
    assert_eq!(ctors.len(), 2);

    assert_eq!(method_type_param_names(db, view, host, field_idx), None);
    assert_eq!(method_type_param_names(db, view, host, 99), None);
    assert_eq!(
        method_type_param_names(db, view, host, ctors[0]),
        Some(vec![])
    );
    assert_eq!(
        method_type_param_names(db, view, host, ctors[1]),
        Some(vec!["X".to_owned(), "Y".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, host, plain_idx),
        Some(vec![])
    );
    assert_eq!(
        method_type_param_names(db, view, host, single_idx),
        Some(vec!["A".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, host, multi_idx),
        Some(vec!["K".to_owned(), "V".to_owned()])
    );

    // Enum constant is not a callable.
    let red_idx = member_index(db, view, color, "RED");
    assert_eq!(method_type_param_names(db, view, color, red_idx), None);

    // Unknown error TypeId returns None.
    let unknown_tid = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["NonExistent"]),
    );
    assert_eq!(method_type_param_names(db, view, unknown_tid, 0), None);
}

#[test]
fn method_type_param_names_covers_kotlin_classes_and_file_facade_top_level_functions() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    let (kt_sf, kt_file) = tdb.add_kotlin(
        "package kf\n\
         fun <T, U : Number> topGeneric(t: T, u: U): T = t\n\
         fun topPlain(x: Int): Int = x\n\
         val topProp: Int = 1\n\
         class Holder {\n\
             val prop: String = \"\"\n\
             fun <A, B> memberGen(a: A, b: B): A = a\n\
             fun memberPlain() {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, kt_file);

    // File facade top-level functions.
    let facade = source_facade(db, kt_sf).expect("kotlin file facade");
    assert_eq!(
        method_type_param_names(db, view, facade, 0),
        Some(vec!["T".to_owned(), "U".to_owned()])
    );
    assert_eq!(method_type_param_names(db, view, facade, 1), Some(vec![]));
    // Top-level property and class items are not functions.
    assert_eq!(method_type_param_names(db, view, facade, 2), None);
    assert_eq!(method_type_param_names(db, view, facade, 3), None);
    assert_eq!(method_type_param_names(db, view, facade, 99), None);

    // Class members.
    let holder = class_id(db, view, "kf", "Holder");
    let prop_idx = member_index(db, view, holder, "prop");
    let gen_idx = member_index(db, view, holder, "memberGen");
    let plain_idx = member_index(db, view, holder, "memberPlain");
    assert_eq!(method_type_param_names(db, view, holder, prop_idx), None);
    assert_eq!(
        method_type_param_names(db, view, holder, gen_idx),
        Some(vec!["A".to_owned(), "B".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, holder, plain_idx),
        Some(vec![])
    );
}

#[test]
fn method_type_param_names_covers_local_anonymous_and_bytecode_classes() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "lib/Api",
            ClassFileBuilder::build(
                &ClassSpec::new("lib/Api")
                    .fields(&[FieldSpec::new("count", "I")])
                    .methods(&[
                        MethodSpec::new("<init>", "(Ljava/lang/Object;)V")
                            .sig("<C:Ljava/lang/Object;>(TC;)V"),
                        MethodSpec::new("transform", "(Ljava/lang/Object;)Ljava/lang/Object;")
                            .sig("<I:Ljava/lang/Object;O:Ljava/lang/Object;>(TI;)TO;"),
                        MethodSpec::new("ping", "()V"),
                    ]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    let (sf, file) = tdb.add_java(
        "package p;\n\
         class Host {\n\
             void m() {\n\
                 class Local {\n\
                     int f;\n\
                     <C> Local(C c) {}\n\
                     <L, R> void run(L l, R r) {}\n\
                 }\n\
                 new Object() {\n\
                     <Z> Z id(Z z) { return z; }\n\
                 };\n\
             }\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = view_of(db, file);

    // Bytecode class.
    let api = classpath_type_id(db, "lib", "Api").expect("lib.Api");
    let count_idx = member_index(db, view, api, "count");
    let transform_idx = member_index(db, view, api, "transform");
    let ping_idx = member_index(db, view, api, "ping");
    let api_ctors = ctor_indices(db, view, api);
    assert_eq!(method_type_param_names(db, view, api, count_idx), None);
    assert_eq!(
        method_type_param_names(db, view, api, api_ctors[0]),
        Some(vec!["C".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, api, transform_idx),
        Some(vec!["I".to_owned(), "O".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, api, ping_idx),
        Some(vec![])
    );

    // Local & anonymous classes.
    let (func, bwsm) = body_with_local_class(db, sf);
    let local = local_class_type_id(db, &bwsm.body, func, 0).expect("Local");
    let anon = anonymous_class_type_id(db, func, 0);

    let f_idx = local_member_index(db, local, "f");
    let ctor_idx = local_member_index(db, local, "<init>");
    let run_idx = local_member_index(db, local, "run");
    let id_idx = local_member_index(db, anon, "id");

    assert_eq!(method_type_param_names(db, view, local, f_idx), None);
    assert_eq!(
        method_type_param_names(db, view, local, ctor_idx),
        Some(vec!["C".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, local, run_idx),
        Some(vec!["L".to_owned(), "R".to_owned()])
    );
    assert_eq!(
        method_type_param_names(db, view, anon, id_idx),
        Some(vec!["Z".to_owned()])
    );
}

// ============================================================================
// source_signature & declared_signature
// ============================================================================

#[test]
fn source_signature_and_declared_signature_cover_java_kotlin_and_body_members() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    let (java_sf, java_file) = tdb.add_java(
        "package p;\n\
         class Sample {\n\
             int field;\n\
             <C> Sample(C c) throws Exception {}\n\
             <T extends Number> String fmt(T first, String... rest) throws Exception, RuntimeException {\n\
                 return \"\";\n\
             }\n\
             void nothing() {}\n\
         }\n",
    );
    let (kt_sf, kt_file) = tdb.add_kotlin(
        "package k\n\
         class KSample {\n\
             val x: Int = 1\n\
             fun expr(a: Int) = a\n\
             fun <T> block(vararg items: T): Int { return 0 }\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    // Direct source_signature test on extracted FunctionItem.
    let jtree = declarations_in(db, jview, java_sf);
    let Item::Class(sample_item) = &jtree.items[0] else {
        panic!("expected Sample class item");
    };
    let fmt_fn = sample_item
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Method(f) if f.name.as_str() == "fmt" => Some(f),
            _ => None,
        })
        .expect("fmt FunctionItem");
    let sig = source_signature(fmt_fn);
    assert_eq!(sig.name, "fmt");
    assert_eq!(sig.params.len(), 2);
    assert_eq!(sig.type_params.len(), 1);
    assert_eq!(sig.type_params[0].0, "T");
    assert!(sig.varargs);
    assert!(!sig.constructor);
    assert!(!sig.expression_body);
    assert!(sig.ret.is_some());
    assert_eq!(sig.throws.len(), 2);

    // declared_signature on Java Sample.
    let sample = class_id(db, jview, "p", "Sample");
    let field_idx = member_index(db, jview, sample, "field");
    let fmt_idx = member_index(db, jview, sample, "fmt");
    let nothing_idx = member_index(db, jview, sample, "nothing");
    let ctor_idx = ctor_indices(db, jview, sample)[0];

    assert!(declared_signature(db, jview, sample, field_idx).is_none());
    let ctor_sig = declared_signature(db, jview, sample, ctor_idx).expect("ctor sig");
    assert_eq!(ctor_sig.name, "<init>");
    assert!(ctor_sig.constructor);
    assert!(ctor_sig.ret.is_none());
    assert_eq!(ctor_sig.type_params.len(), 1);
    assert_eq!(ctor_sig.throws.len(), 1);

    let fmt_sig = declared_signature(db, jview, sample, fmt_idx).expect("fmt sig");
    assert!(fmt_sig.varargs);
    assert!(!fmt_sig.constructor);

    let nothing_sig = declared_signature(db, jview, sample, nothing_idx).expect("nothing sig");
    assert!(nothing_sig.params.is_empty());
    assert!(!nothing_sig.varargs);

    // declared_signature on Kotlin KSample.
    let _ = kt_sf;
    let ksample = class_id(db, kview, "k", "KSample");
    let x_idx = member_index(db, kview, ksample, "x");
    let expr_idx = member_index(db, kview, ksample, "expr");
    let block_idx = member_index(db, kview, ksample, "block");
    assert!(declared_signature(db, kview, ksample, x_idx).is_none());

    let expr_sig = declared_signature(db, kview, ksample, expr_idx).expect("expr sig");
    assert!(expr_sig.expression_body);
    assert!(expr_sig.ret.is_none());
    assert_eq!(expr_sig.params.len(), 1);

    let block_sig = declared_signature(db, kview, ksample, block_idx).expect("block sig");
    assert!(!block_sig.expression_body);
    assert!(block_sig.varargs);
    assert!(block_sig.ret.is_some());
    assert_eq!(block_sig.type_params.len(), 1);
}

#[test]
fn declared_signature_bytecode_enhances_java_optional_only_in_kotlin_view() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[(
            "java/util/Optional",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Optional")
                    .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        MethodSpec::new("ofNullable", "(Ljava/lang/Object;)Ljava/util/Optional;")
                            .access(ACC_PUBLIC | ACC_STATIC)
                            .sig("<T:Ljava/lang/Object;>(TT;)Ljava/util/Optional<TT;>;"),
                        MethodSpec::new("get", "()Ljava/lang/Object;").sig("()TT;"),
                        MethodSpec::new("collect", "([Ljava/lang/String;)V")
                            .access(ACC_PUBLIC | ACC_VARARGS)
                            .exceptions(&["java/lang/Exception"]),
                    ]),
            ),
        )],
    );
    tdb.add_java(JAVA_STD_STUBS);
    let (_, java_file) = tdb.add_java("package reader; class J {}\n");
    let (_, kt_file) = tdb.add_kotlin("package reader\nclass K\n");
    tdb.seal_workspace();
    let db = tdb.db();
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    let opt = classpath_type_id(db, "java.util", "Optional").expect("java.util.Optional");
    let of_nullable_idx = member_index(db, kview, opt, "ofNullable");
    let get_idx = member_index(db, kview, opt, "get");
    let collect_idx = member_index(db, jview, opt, "collect");

    // In Kotlin view, java_enhancements::enhance applies:
    // ofNullable: param T?, ret Optional<T & Any> (NotNull).
    let k_of_nullable = declared_signature(db, kview, opt, of_nullable_idx).expect("k ofNullable");
    assert!(matches!(
        k_of_nullable.params[0].unannotated(),
        TypeRef::TypeVariable {
            nullable: Nullability::Nullable,
            ..
        }
    ));
    let Some(TypeRef::Named {
        nullable: ret_null,
        type_args,
        ..
    }) = k_of_nullable.ret.as_ref().map(TypeRef::unannotated)
    else {
        panic!("expected enhanced Optional<T & Any> return");
    };
    assert_eq!(*ret_null, Nullability::NotNull);
    assert!(matches!(type_args[0], TypeRef::DefinitelyNonNull(_)));

    // get(): ret T & Any.
    let k_get = declared_signature(db, kview, opt, get_idx).expect("k get");
    assert!(matches!(k_get.ret, Some(TypeRef::DefinitelyNonNull(_))));

    // In Java view, NO enhancement is applied: platform Unknown nullability stays intact.
    let j_of_nullable = declared_signature(db, jview, opt, of_nullable_idx).expect("j ofNullable");
    assert!(matches!(
        j_of_nullable.params[0].unannotated(),
        TypeRef::TypeVariable {
            nullable: Nullability::Unknown,
            ..
        }
    ));
    assert!(matches!(
        j_of_nullable.ret.as_ref().map(TypeRef::unannotated),
        Some(TypeRef::Named {
            nullable: Nullability::Unknown,
            ..
        })
    ));

    // Bytecode varargs & throws.
    let collect_sig = declared_signature(db, jview, opt, collect_idx).expect("collect");
    assert!(collect_sig.varargs);
    assert_eq!(collect_sig.throws.len(), 1);
}
