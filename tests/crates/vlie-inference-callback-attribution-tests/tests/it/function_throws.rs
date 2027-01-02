// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_callback_attribution::function_throws`].

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_callback_attribution::function_throws::function_type_throws;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common;

fn java_setup(extra_java: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    let src = format!(
        "package test;\n\
         import java.lang.*;\n\
         public class Host {{ void anchor() {{}} }}\n\
         public class CustomException extends Exception {{}}\n\
         public class SubIOException extends IOException {{}}\n\
         public interface Marker {{}}\n\
         {extra_java}"
    );
    let (sf, _) = db.add_java(&src);
    db.seal_workspace();
    (db, sf)
}

fn anchor_func<'db>(db: &'db dyn Db, sf: SourceFile) -> FunctionLoc<'db> {
    FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0)
}

fn class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, args, Nullability::NotNull)
}

fn thrown_type_ids<'db>(db: &'db dyn Db, thrown: &[Type<'db>]) -> Vec<TypeId<'db>> {
    thrown
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Applied { base, .. } => *base,
            other => panic!("expected Applied exception type, got {other:?}"),
        })
        .collect()
}

#[test]
fn missing_file_id_returns_none() {
    let (db, _sf) = java_setup("");
    let missing = FunctionLoc::of_member(db.db(), FileId::new(9999), ItemLoc::top_level(0), 0);
    let runnable = class_ty(db.db(), "java.lang", "Runnable", &[]);
    assert!(function_type_throws(db.db(), missing, runnable).is_none());
}

#[test]
fn functional_interfaces_without_throws_return_empty_vec() {
    let (db, sf) = java_setup("public interface PlainSam { int compute(String s); }\n");
    let func = anchor_func(db.db(), sf);
    let j_str = class_ty(db.db(), "java.lang", "String", &[]);
    let j_int = class_ty(db.db(), "java.lang", "Integer", &[]);

    let targets = [
        class_ty(db.db(), "java.lang", "Runnable", &[]),
        class_ty(
            db.db(),
            "java.util.function",
            "Supplier",
            &[TypeArg::Invariant(j_str)],
        ),
        class_ty(
            db.db(),
            "java.util.function",
            "Function",
            &[TypeArg::Invariant(j_str), TypeArg::Invariant(j_int)],
        ),
        class_ty(db.db(), "test", "PlainSam", &[]),
    ];

    for iface in targets {
        let thrown = function_type_throws(db.db(), func, iface).expect("functional interface");
        assert!(thrown.is_empty());
    }
}

#[test]
fn single_and_multiple_exceptions_preserve_declaration_order() {
    let (db, sf) = java_setup(
        "public interface SingleThrow { void run() throws IOException; }\n\
         public interface MultiThrow {\n\
             String go(int x) throws IOException, CustomException, RuntimeException;\n\
         }\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let custom_tid = common::resolve_class(db.db(), "test", "CustomException");
    let rt_tid = common::resolve_class(db.db(), "java.lang", "RuntimeException");

    let single = class_ty(db.db(), "test", "SingleThrow", &[]);
    let single_thrown = function_type_throws(db.db(), func, single).expect("SingleThrow");
    assert_eq!(thrown_type_ids(db.db(), &single_thrown), vec![io_tid]);

    let multi = class_ty(db.db(), "test", "MultiThrow", &[]);
    let multi_thrown = function_type_throws(db.db(), func, multi).expect("MultiThrow");
    assert_eq!(
        thrown_type_ids(db.db(), &multi_thrown),
        vec![io_tid, custom_tid, rt_tid]
    );
}

#[test]
fn generic_functional_interface_substitutes_exception_type_parameters() {
    let (db, sf) = java_setup(
        "public interface ThrowingFn<T, R, E extends Exception> {\n\
             R apply(T t) throws E;\n\
         }\n\
         public interface DualThrow<E1 extends Exception, E2 extends Exception> {\n\
             void run() throws E1, E2;\n\
         }\n",
    );
    let func = anchor_func(db.db(), sf);
    let j_str = class_ty(db.db(), "java.lang", "String", &[]);
    let j_int = class_ty(db.db(), "java.lang", "Integer", &[]);
    let io_ty = class_ty(db.db(), "java.lang", "IOException", &[]);
    let custom_ty = class_ty(db.db(), "test", "CustomException", &[]);
    let rt_ty = class_ty(db.db(), "java.lang", "RuntimeException", &[]);

    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let custom_tid = common::resolve_class(db.db(), "test", "CustomException");
    let rt_tid = common::resolve_class(db.db(), "java.lang", "RuntimeException");

    let fn_io = class_ty(
        db.db(),
        "test",
        "ThrowingFn",
        &[
            TypeArg::Invariant(j_str),
            TypeArg::Invariant(j_int),
            TypeArg::Invariant(io_ty),
        ],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, fn_io).expect("fn_io")
        ),
        vec![io_tid]
    );

    let fn_custom = class_ty(
        db.db(),
        "test",
        "ThrowingFn",
        &[
            TypeArg::Invariant(j_str),
            TypeArg::Invariant(j_int),
            TypeArg::Invariant(custom_ty),
        ],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, fn_custom).expect("fn_custom")
        ),
        vec![custom_tid]
    );

    let fn_rt = class_ty(
        db.db(),
        "test",
        "ThrowingFn",
        &[
            TypeArg::Invariant(j_str),
            TypeArg::Invariant(j_int),
            TypeArg::Invariant(rt_ty),
        ],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, fn_rt).expect("fn_rt")
        ),
        vec![rt_tid]
    );

    let dual = class_ty(
        db.db(),
        "test",
        "DualThrow",
        &[TypeArg::Invariant(io_ty), TypeArg::Invariant(custom_ty)],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, dual).expect("dual")
        ),
        vec![io_tid, custom_tid]
    );
}

#[test]
fn raw_and_wildcard_generic_throwing_functional_interfaces() {
    let (db, sf) = java_setup(
        "public interface BoundedThrow<E extends Exception> {\n\
             void run() throws E;\n\
         }\n",
    );
    let func = anchor_func(db.db(), sf);
    let exc_tid = common::resolve_class(db.db(), "java.lang", "Exception");
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let io_ty = class_ty(db.db(), "java.lang", "IOException", &[]);

    let raw = class_ty(db.db(), "test", "BoundedThrow", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, raw).expect("raw")
        ),
        vec![exc_tid]
    );

    let star = class_ty(db.db(), "test", "BoundedThrow", &[TypeArg::Star]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, star).expect("star")
        ),
        vec![exc_tid]
    );

    let cov = class_ty(
        db.db(),
        "test",
        "BoundedThrow",
        &[TypeArg::Covariant(io_ty)],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, cov).expect("cov")
        ),
        vec![io_tid]
    );

    let contra = class_ty(
        db.db(),
        "test",
        "BoundedThrow",
        &[TypeArg::Contravariant(io_ty)],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, contra).expect("contra")
        ),
        vec![io_tid]
    );
}

#[test]
fn inherited_and_specialized_throws_clauses() {
    let (db, sf) = java_setup(
        "public interface BaseThrow { void run() throws IOException; }\n\
         public interface SubThrow extends BaseThrow {}\n\
         public interface GenThrow<E extends Exception> { void run() throws E; }\n\
         public interface SpecializedThrow extends GenThrow<IOException> {}\n\
         public interface ReSpecialized<X extends Exception> extends GenThrow<X> {}\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let custom_tid = common::resolve_class(db.db(), "test", "CustomException");
    let custom_ty = class_ty(db.db(), "test", "CustomException", &[]);

    let sub = class_ty(db.db(), "test", "SubThrow", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, sub).expect("SubThrow")
        ),
        vec![io_tid]
    );

    let spec = class_ty(db.db(), "test", "SpecializedThrow", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, spec).expect("SpecializedThrow")
        ),
        vec![io_tid]
    );

    let respec = class_ty(
        db.db(),
        "test",
        "ReSpecialized",
        &[TypeArg::Invariant(custom_ty)],
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, respec).expect("ReSpecialized")
        ),
        vec![custom_tid]
    );
}

#[test]
fn merged_override_equivalent_methods_intersect_throws_and_reject_incompatible_returns() {
    let (db, sf) = java_setup(
        "public interface ThrowA { void run() throws IOException, CustomException; }\n\
         public interface ThrowB { void run() throws IOException; }\n\
         public interface MergedAB extends ThrowA, ThrowB {}\n\
         public interface NoThrow { void run(); }\n\
         public interface MergedNoThrow extends ThrowA, NoThrow {}\n\
         public interface BroadRet { Object make() throws IOException, CustomException; }\n\
         public interface NarrowRet { String make() throws IOException; }\n\
         public interface MergedCovariantRet extends BroadRet, NarrowRet {}\n\
         public interface BadRetA { int f() throws IOException; }\n\
         public interface BadRetB { String f() throws IOException; }\n\
         public interface IncompatibleMerged extends BadRetA, BadRetB {}\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");

    let merged_ab = class_ty(db.db(), "test", "MergedAB", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, merged_ab).expect("MergedAB")
        ),
        vec![io_tid]
    );

    let merged_none = class_ty(db.db(), "test", "MergedNoThrow", &[]);
    assert!(
        function_type_throws(db.db(), func, merged_none)
            .expect("MergedNoThrow")
            .is_empty()
    );

    let merged_cov = class_ty(db.db(), "test", "MergedCovariantRet", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, merged_cov).expect("MergedCovariantRet")
        ),
        vec![io_tid]
    );

    let incompatible = class_ty(db.db(), "test", "IncompatibleMerged", &[]);
    assert!(function_type_throws(db.db(), func, incompatible).is_none());
}

#[test]
fn object_methods_default_and_static_methods_do_not_break_sam_throws() {
    let (db, sf) = java_setup(
        "public interface RichSam {\n\
             void exec() throws IOException;\n\
             boolean equals(Object o);\n\
             String toString();\n\
             int hashCode();\n\
             default void helper() {}\n\
             static void util() {}\n\
         }\n\
         public interface OnlyObjectMethods {\n\
             boolean equals(Object o);\n\
             String toString();\n\
         }\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");

    let rich = class_ty(db.db(), "test", "RichSam", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, rich).expect("RichSam")
        ),
        vec![io_tid]
    );

    let only_obj = class_ty(db.db(), "test", "OnlyObjectMethods", &[]);
    assert!(function_type_throws(db.db(), func, only_obj).is_none());
}

#[test]
fn generic_abstract_method_still_reports_throws_clause() {
    let (db, sf) = java_setup(
        "public interface GenericMethodSam {\n\
             <T> T transform(T x) throws IOException, CustomException;\n\
         }\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let custom_tid = common::resolve_class(db.db(), "test", "CustomException");

    let gen_sam = class_ty(db.db(), "test", "GenericMethodSam", &[]);
    let thrown = function_type_throws(db.db(), func, gen_sam).expect("GenericMethodSam");
    assert_eq!(thrown_type_ids(db.db(), &thrown), vec![io_tid, custom_tid]);
}

#[test]
fn intersection_types_with_throwing_sams() {
    let (db, sf) = java_setup(
        "public interface ThrowRun { void run() throws IOException; }\n\
         public interface ThrowRunExtra { void run() throws IOException, CustomException; }\n\
         public interface OtherSam { int other() throws IOException; }\n\
         public interface Marker2 {}\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let marker = class_ty(db.db(), "test", "Marker", &[]);
    let marker2 = class_ty(db.db(), "test", "Marker2", &[]);
    let obj = class_ty(db.db(), "java.lang", "Object", &[]);
    let str_ty = class_ty(db.db(), "java.lang", "String", &[]);
    let run = class_ty(db.db(), "test", "ThrowRun", &[]);
    let run_extra = class_ty(db.db(), "test", "ThrowRunExtra", &[]);
    let other = class_ty(db.db(), "test", "OtherSam", &[]);

    let marker_and_run = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([marker, run])),
        Nullability::NotNull,
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, marker_and_run).expect("Marker & ThrowRun")
        ),
        vec![io_tid]
    );

    let obj_and_run = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([obj, run])),
        Nullability::NotNull,
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, obj_and_run).expect("Object & ThrowRun")
        ),
        vec![io_tid]
    );

    let merged_inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([run_extra, run])),
        Nullability::NotNull,
    );
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), func, merged_inter).expect("ThrowRunExtra & ThrowRun")
        ),
        vec![io_tid]
    );

    let class_comp = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([str_ty, run])),
        Nullability::NotNull,
    );
    assert!(function_type_throws(db.db(), func, class_comp).is_none());

    let two_sams = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([run, other])),
        Nullability::NotNull,
    );
    assert!(function_type_throws(db.db(), func, two_sams).is_none());

    let markers_only = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([marker, marker2])),
        Nullability::NotNull,
    );
    assert!(function_type_throws(db.db(), func, markers_only).is_none());
}

#[test]
fn non_functional_types_sealed_interfaces_and_non_applied_kinds_return_none() {
    let (db, sf) = java_setup(
        "public interface DefaultOnly { default void f() throws IOException {} }\n\
         public interface TwoMethods { void a() throws IOException; void b(); }\n\
         public enum Color { RED }\n\
         public record Pair(int a, int b) {}\n\
         public @interface Tag {}\n\
         public sealed interface SealedThrow permits SealedImpl { void run() throws IOException; }\n\
         public final class SealedImpl implements SealedThrow { public void run() {} }\n\
         public class GenericHost<T> {}\n",
    );
    let func = anchor_func(db.db(), sf);
    let io_ty = class_ty(db.db(), "java.lang", "IOException", &[]);
    let gen_tid = common::resolve_class(db.db(), "test", "GenericHost");
    let unresolved = common::applied_ty(
        db.db(),
        TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("test", &["Missing"]),
        ),
        &[],
        Nullability::NotNull,
    );

    let non_functional = [
        class_ty(db.db(), "java.lang", "String", &[]),
        class_ty(db.db(), "java.lang", "Exception", &[]),
        class_ty(db.db(), "test", "Marker", &[]),
        class_ty(db.db(), "test", "DefaultOnly", &[]),
        class_ty(db.db(), "test", "TwoMethods", &[]),
        class_ty(db.db(), "test", "Color", &[]),
        class_ty(db.db(), "test", "Pair", &[]),
        class_ty(db.db(), "test", "Tag", &[]),
        class_ty(db.db(), "test", "SealedThrow", &[]),
        unresolved,
        common::prim_ty(db.db(), PrimitiveType::Int),
        Type::new_unit(db.db()),
        Type::new_error(db.db()),
        Type::new_never(db.db(), Nullability::NotNull),
        common::array_ty(db.db(), io_ty),
        common::fn_ty(db.db(), None, &[], Type::new_unit(db.db()), false),
        Type::new(
            db.db(),
            TypeKind::TypeParam {
                owner: gen_tid,
                index: 0,
            },
            Nullability::NotNull,
        ),
    ];

    for ty in non_functional {
        assert!(function_type_throws(db.db(), func, ty).is_none());
    }
}

#[test]
fn cross_package_throws_resolved_in_declaring_file_scope() {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    db.add_java(
        "package exc;\n\
         public class DomainException extends Exception {}\n",
    );
    db.add_java(
        "package api;\n\
         import exc.DomainException;\n\
         public interface DomainTask { void execute() throws DomainException; }\n",
    );
    let (caller_sf, _) = db.add_java(
        "package caller;\n\
         public class Caller { void call() {} }\n",
    );
    db.seal_workspace();

    let caller_func = anchor_func(db.db(), caller_sf);
    let task_ty = class_ty(db.db(), "api", "DomainTask", &[]);
    let domain_exc_tid = common::resolve_class(db.db(), "exc", "DomainException");

    let thrown = function_type_throws(db.db(), caller_func, task_ty).expect("DomainTask");
    assert_eq!(thrown_type_ids(db.db(), &thrown), vec![domain_exc_tid]);
}

#[test]
fn kotlin_function_loc_handles_java_throwing_sam_and_distinguishes_kotlin_fun_interface() {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    common::add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package jtest;\n\
         public class JHost { void anchor() {} }\n\
         public interface JThrowing { void run() throws IOException; }\n\
         public interface JGenThrow<E extends Exception> { void run() throws E; }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package ktest\n\
         fun anchor() {}\n\
         fun interface KtSam { fun run(x: Int): String }\n\
         interface KtPlain { fun run(x: Int): String }\n",
    );
    db.seal_workspace();

    let kt_func = anchor_func(db.db(), kt_sf);
    let java_func = anchor_func(db.db(), java_sf);
    let io_tid = common::resolve_class(db.db(), "java.lang", "IOException");
    let io_ty = class_ty(db.db(), "java.lang", "IOException", &[]);

    let j_throw = class_ty(db.db(), "jtest", "JThrowing", &[]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), kt_func, j_throw).expect("JThrowing from Kotlin")
        ),
        vec![io_tid]
    );

    let j_gen = class_ty(db.db(), "jtest", "JGenThrow", &[TypeArg::Invariant(io_ty)]);
    assert_eq!(
        thrown_type_ids(
            db.db(),
            &function_type_throws(db.db(), kt_func, j_gen).expect("JGenThrow from Kotlin")
        ),
        vec![io_tid]
    );

    let kt_sam = class_ty(db.db(), "ktest", "KtSam", &[]);
    assert!(
        function_type_throws(db.db(), kt_func, kt_sam)
            .expect("KtSam from Kotlin")
            .is_empty()
    );

    let kt_plain = class_ty(db.db(), "ktest", "KtPlain", &[]);
    assert!(function_type_throws(db.db(), kt_func, kt_plain).is_none());
    assert!(
        function_type_throws(db.db(), java_func, kt_plain)
            .expect("KtPlain from Java")
            .is_empty()
    );
}
