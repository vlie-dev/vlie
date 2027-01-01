// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

use crate::infer_compat::context::InferenceContext;
use crate::infer_compat::infer::{Bound, BoundSource};

use crate::infer_compat::walk::call::{
    extract_postponed_bindings, record_lambda_return_postponed_bindings, type_arg_inner,
};
use crate::infer_compat::walk::func::refine_sam_return_type_arg;

#[test]
fn fixup_substitutes_inference_variables_in_every_compound_position() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
    let id = InferVarId::new(7);
    let fixed = Type::new_never(db, Nullability::NotNull);
    let error = Type::new_error(db);
    let solved = rustc_hash::FxHashMap::from_iter([(id, fixed)]);
    let missing = rustc_hash::FxHashMap::default();
    let compound_types = |leaf| {
        let other = Type::new_unit(db);
        [
            TypeKind::Applied {
                base: owner,
                args: Box::new([]),
                outer: Some(leaf),
            },
            TypeKind::Applied {
                base: owner,
                args: Box::new([TypeArg::Invariant(leaf), TypeArg::Covariant(other)]),
                outer: None,
            },
            TypeKind::Applied {
                base: owner,
                args: Box::new([TypeArg::Covariant(leaf), TypeArg::Star]),
                outer: None,
            },
            TypeKind::Applied {
                base: owner,
                args: Box::new([TypeArg::Contravariant(leaf)]),
                outer: None,
            },
            TypeKind::Array(leaf),
            TypeKind::Function {
                receiver: Some(leaf),
                params: Box::new([other]),
                ret: other,
                suspend: true,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([leaf]),
                ret: other,
                suspend: false,
            },
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: leaf,
                suspend: false,
            },
            TypeKind::Intersection(Box::new([other, leaf])),
            TypeKind::Captured {
                owner,
                index: 0,
                upper: leaf,
                lower: None,
                site: CaptureSite::Expression(0),
                siblings: Box::default(),
            },
            TypeKind::Captured {
                owner,
                index: 0,
                upper: other,
                lower: Some(leaf),
                site: CaptureSite::Expression(0),
                siblings: Box::default(),
            },
            TypeKind::Flexible {
                lower: leaf,
                upper: other,
            },
            TypeKind::Flexible {
                lower: other,
                upper: leaf,
            },
        ]
        .map(|kind| Type::new(db, kind, Nullability::Nullable))
    };

    for flavour in [
        InferVarFlavour::BuilderReceiver,
        InferVarFlavour::Invocation,
    ] {
        let leaf = Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull);
        for ((ty, expected_fixed), expected_error) in compound_types(leaf)
            .into_iter()
            .zip(compound_types(fixed))
            .zip(compound_types(error))
        {
            let resolved = crate::infer_compat::walk::substitute_solved_infer_vars(db, ty, &solved);
            assert_eq!(
                resolved,
                expected_fixed,
                "solved {flavour:?} in {:?}",
                ty.kind(db)
            );
            assert!(
                !resolved.has_solver_state(db),
                "solved {flavour:?} in {:?}",
                ty.kind(db)
            );
            let unresolved =
                crate::infer_compat::walk::substitute_solved_infer_vars(db, ty, &missing);
            assert_eq!(
                unresolved,
                expected_error,
                "missing {flavour:?} in {:?}",
                ty.kind(db)
            );
            assert!(
                !unresolved.has_solver_state(db),
                "missing {flavour:?} in {:?}",
                ty.kind(db)
            );
        }
    }
}

#[test]
fn fixup_settles_a_definitely_non_null_inference_variable() {
    let db = TestDb::default();
    let db = db.db();
    let id = InferVarId::new(7);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let any = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Bytecode,
                FqName::from_segments("kotlin", &["Any"]),
            ),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let ty = Type::new(
        db,
        TypeKind::Intersection(Box::new([variable, any])),
        Nullability::NotNull,
    );
    let fixed = Type::new_never(db, Nullability::Nullable);
    let solved = rustc_hash::FxHashMap::from_iter([(id, fixed)]);
    assert_eq!(
        crate::infer_compat::walk::substitute_solved_infer_vars(db, ty, &solved),
        Type::new_never(db, Nullability::NotNull)
    );
    assert_eq!(
        crate::infer_compat::walk::substitute_solved_infer_vars(
            db,
            ty,
            &rustc_hash::FxHashMap::default()
        ),
        Type::new_error(db)
    );
}

/// Run full-body inference over the top-level function of `sf` and collect its
/// diagnostics.
fn infer_diagnostics(
    db: &dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
) -> Vec<vlie_diagnostics::DiagnosticKind> {
    infer_diagnostics_at(db, sf, 0, 0)
}

/// Like [`infer_diagnostics`], but targets the `member_index`-th method of the
/// `top_level`-th top-level item.
fn infer_diagnostics_at(
    db: &dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member_index: u32,
) -> Vec<vlie_diagnostics::DiagnosticKind> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member_index,
    );
    crate::infer_compat::inference(db, func)
        .diagnostics
        .iter()
        .map(|d| d.kind)
        .collect()
}

fn checked_exception_db(source: &str) -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Throwable extends Object {}");
    db.add_java("package java.lang; public class Exception extends Throwable {}");
    db.add_java("package java.lang; public class RuntimeException extends Exception {}");
    db.add_java(
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }",
    );
    db.seal_workspace();
    (db, file)
}

#[test]
fn checked_exception_walk_preserves_scoped_diagnostics() {
    use vlie_diagnostics::DiagnosticKind as K;

    let source = "
        class T {
            void f() throws First {
                try { raiseFirst(); } catch (Exception e) { throw e; }
                try { unresolved(); } catch (Second e) {}
                try (Resource r = new Resource()) {}
                try {
                    AllowsSecond outer = () -> {
                        Plain inner = () -> raiseSecond();
                        raiseSecond();
                    };
                    raiseSecond();
                } catch (Second e) {}
                raiseSecond();
                raiseFirst();
            }
            void raiseFirst() throws First {}
            void raiseSecond() throws Second {}
        }
        class First extends Exception {}
        class Second extends Exception {}
        class Resource implements AutoCloseable {
            public void close() throws Second {}
        }
        interface AllowsSecond { void run() throws Second; }
        interface Plain { void run(); }";
    let (db, file) = checked_exception_db(source);
    let func = FunctionLoc::of_member(
        db.db(),
        file.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = crate::infer_compat::inference(db.db(), func);
    let diagnostics: Vec<_> = result
        .diagnostics_at(vlie_hir_queries::body_base_offset(db.db(), func))
        .filter(|d| {
            matches!(
                d.kind,
                K::UnreportedCheckedException
                    | K::UnreportedExceptionImplicitClose
                    | K::ExceptionNeverThrownInTry
            )
        })
        .map(|d| {
            let start = usize::from(d.range.start());
            let tail = &source[start..];
            let start = start + tail.len() - tail.trim_start().len();
            (d.kind, start, d.args[0].clone())
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            (
                K::UnreportedExceptionImplicitClose,
                source.find("r = new Resource()").unwrap(),
                smol_str::SmolStr::new_static("Second"),
            ),
            (
                K::UnreportedCheckedException,
                source.find("() -> raiseSecond()").unwrap() + "() -> ".len(),
                smol_str::SmolStr::new_static("Second"),
            ),
            (
                K::UnreportedCheckedException,
                source.rfind("raiseSecond();").unwrap(),
                smol_str::SmolStr::new_static("Second"),
            ),
        ]
    );
}

#[test]
fn checked_exception_walk_reports_deep_throw_on_default_stack() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::{HirNode, WalkStep, function_body, walk_body};
    use vlie_runtime::depth;

    // Each unbraced while expands to a loop and a block in HIR. This makes
    // the HIR path deeper than the parser's statement nesting.
    let nesting = depth::MAX_DEPTH as usize * 2 / 3;
    let prefix = format!(
        "class T {{ void f(boolean flag, Exception e) {{ {}",
        "while (flag) ".repeat(nesting),
    );
    let throw_start = prefix.trim_end().len();
    let source = format!("{prefix}throw e; }} }}");
    // Warm parsing and lowering on the analysis stack before running inference
    // on a fresh thread with the platform's default stack size.
    let (db, file) = std::thread::Builder::new()
        .stack_size(depth::stack_size())
        .spawn(move || {
            let (db, file) = checked_exception_db(&source);
            let func = vlie_hir_queries::file_functions(db.db(), file)[0];
            let bwsm = function_body(db.db(), func);
            let mut level = 0;
            let mut reached = false;
            walk_body(&bwsm.body, |step| match step {
                WalkStep::Enter(HirNode::Expr(expr)) => {
                    level += 1;
                    if matches!(bwsm.body.exprs[expr], vlie_hir_queries::Expr::Throw(_)) {
                        assert!(level > depth::MAX_DEPTH);
                        reached = true;
                    }
                }
                WalkStep::Exit(HirNode::Expr(_)) => level -= 1,
                _ => {}
            });
            assert!(reached, "lowering must retain the innermost throw");
            drop(bwsm);
            (db, file)
        })
        .unwrap()
        .join()
        .unwrap();
    std::thread::Builder::new()
        .name("checked-exception-inference".into())
        .spawn(move || {
            let func = vlie_hir_queries::file_functions(db.db(), file)[0];
            let result = crate::infer_compat::inference(db.db(), func);
            let throws: Vec<_> = result
                .diagnostics_at(vlie_hir_queries::body_base_offset(db.db(), func))
                .filter(|d| d.kind == DiagnosticKind::UnreportedCheckedException)
                .map(|d| usize::from(d.range.start()))
                .collect();
            assert_eq!(throws, [throw_start]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn checked_exception_thrown_set_reaches_deep_call_on_default_stack() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_runtime::depth;

    // Each unbraced while adds a loop and a block to the try body's HIR.
    let nesting = depth::MAX_DEPTH as usize * 2 / 3;
    let prefix = format!(
        "class First extends Exception {{}} class Second extends Exception {{}}
         class T {{ void raise() throws First {{}} void f(boolean flag) {{ try {{ {}raise(); }}
         catch (First e) {{}} catch (",
        "while (flag) ".repeat(nesting),
    );
    let never_thrown = prefix.rfind("catch (").unwrap();
    let source = format!("{prefix}Second e) {{}} }} }}");
    // Warm parsing and lowering on the analysis stack before running inference
    // on a fresh thread with the platform's default stack size.
    let (db, file) = std::thread::Builder::new()
        .stack_size(depth::stack_size())
        .spawn(move || {
            let (db, file) = checked_exception_db(&source);
            for func in vlie_hir_queries::file_functions(db.db(), file) {
                vlie_hir_queries::function_body(db.db(), func);
            }
            (db, file)
        })
        .unwrap()
        .join()
        .unwrap();
    std::thread::Builder::new()
        .name("checked-exception-thrown-set".into())
        .spawn(move || {
            let never_thrown_catches: Vec<_> = vlie_hir_queries::file_functions(db.db(), file)
                .into_iter()
                .flat_map(|func| {
                    crate::infer_compat::inference(db.db(), func)
                        .diagnostics_at(vlie_hir_queries::body_base_offset(db.db(), func))
                        .collect::<Vec<_>>()
                })
                .filter(|d| d.kind == DiagnosticKind::ExceptionNeverThrownInTry)
                .map(|d| (usize::from(d.range.start()), d.args[0].to_string()))
                .collect();
            // Only `Second` is reported: the collection reached the deep call.
            assert_eq!(never_thrown_catches, [(never_thrown, "Second".to_string())]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn java_method_reference_argument_does_not_contradict_the_callees_bounds() {
    // vavr's `Collections.tabulate(n, f, empty(), Array::of)`: `C` is bounded
    // by `Trav<T>`, and every argument and the target agree with `C = Arr<T>`.
    // javac accepts it; no inference failure may be reported.
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); }
         interface Trav<T> {}
         class Arr<T> implements Trav<T> {
           static <T> Arr<T> empty() { return null; }
           static <T> Arr<T> of(T e) { return null; }
           static <T> Arr<T> of(T... es) { return null; }
           static <T> Arr<T> tab(int n, Fn<? super Key, ? extends T> f) {
             return Cols.tab(n, f, empty(), Arr::of);
           }
         }
         class Cols {
           static <C extends Trav<T>, T> C tab(int n, Fn<? super Key, ? extends T> f, C empty, Fn<T[], C> of) {
             return empty;
           }
         }
         class Key {}",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 3);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "a consistent call must not report an inference failure: {diags:?}"
    );
    // §15.12.2.5: against `Fn<T[], C>`, `of(T...)` taking the array whole is
    // more specific than `of(T)` taking it as one element, so the reference
    // returns `Arr<T>`, not `Arr<T[]>`.
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        3,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let ref_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::MethodRef { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))
        .map(|t| crate::infer_compat::TypePrinter::new(db.db()).display_type(t));
    assert!(
        ref_ty.as_deref().is_some_and(|t| !t.contains("Arr<Array")),
        "`Arr::of` must resolve to the varargs `of`, got {ref_ty:?}"
    );
}

#[test]
fn java_lambda_returning_a_primitive_binds_the_boxed_type_not_a_primitive_lower_bound() {
    // §18.2.1: a lambda's body is *compatible* with the function type's
    // return, not merely a subtype of it — boxing allowed. `Box::of`'s `U`
    // must resolve to `Boolean`, not fail from an unboxed `boolean` lower
    // bound (vavr's `get(k).map(v -> Objects.equals(v, x))`-shaped false
    // positive).
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); }
         class Box<T> {
           static boolean eq(Object a, Object b) { return a == b; }
           <U> Box<U> map(Fn<? super T, ? extends U> f) { return null; }
           void f(Box<Object> b, Object x) { b.map(v -> eq(v, x)); }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "a boolean-returning lambda must not report an inference failure: {diags:?}"
    );
}

#[test]
fn java_lambda_returning_a_primitive_boxes_before_filling_a_sam_type_argument() {
    // §4.5.1: a type argument is a reference type. A Java lambda's target is
    // always a declared interface (never vlie's own native function-type
    // syntax), so its own return type is refined into the SAM interface's
    // unconstrained type argument (`refine_sam_return_type_arg`) — an `int`
    // body left there unboxed built `Fn<Tuple2<Integer, Integer>, int>`, not
    // a real type, and the raw primitive it put into the slot then read as
    // an unboxed lower bound that failed to resolve (vavr's
    // `.map(d -> maxProduct(d._1, d._2))`-shaped false positive).
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); }
         class Tuple2<A, B> { A _1; B _2; }
         class Box<T> {
           <U> Box<U> map(Fn<? super T, ? extends U> f) { return null; }
           static int product(int a, int b) { return a * b; }
           void f(Box<Tuple2<Integer, Integer>> b) {
             b.map(d -> product(d._1, d._2));
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "an int-returning lambda must not report an inference failure: {diags:?}"
    );
}

/// BUG-0826, REQ-9913, REQ-9914: Java calls a Kotlin source property
/// through its accessors and reads a Kotlin source member's type as its
/// JVM type, as javac does against kotlinc's class files.
#[test]
fn java_sees_a_kotlin_source_class_as_kotlinc_compiles_it() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package p
         class Box {
             var size: Int = 0
             val ok: Boolean = true
             var isOpen: Boolean = false
             var note: String? = null
             fun count(): Int = 1
             fun label(): String = \"\"
             fun names(): List<String> = listOf(\"a\")
         }",
    );
    let (java, _) = db.add_java(
        "package q;
         import p.Box;
         class User {
             int f(Box b) {
                 b.setSize(2);
                 boolean k = b.getOk() && b.isOpen();
                 b.setOpen(true);
                 String note = b.getNote();
                 String label = b.label();
                 java.util.List<String> names = b.names();
                 return b.getSize() + b.count();
             }
         }",
    );
    db.seal_workspace();
    let diagnostics: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), java)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// BUG-0826, REQ-9913: Java names a Kotlin source file's top-level
/// declarations through its facade class, a generic function included.
#[test]
fn java_calls_kotlin_top_level_declarations_through_the_facade() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Box.kt",
        "package p
         fun top(): Int = 1
         fun <T> same(value: T): T = value
         var version: String = \"1\"",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.BoxKt;
         class User {
             int f() {
                 String v = BoxKt.getVersion();
                 BoxKt.setVersion(\"2\");
                 String same = BoxKt.same(v);
                 return BoxKt.top() + p.BoxKt.top();
             }
         }",
    );
    db.seal_workspace();
    let diagnostics: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), java)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// REQ-9917: Kotlin reads a Java instance getter as the property kotlinc
/// derives from its name, `getURL()` as `url` and `getHTMLText()` as
/// `htmlText`, and reads no static or `void` getter as a property, so a
/// type-qualified `J.Inner` names the nested class beside `getInner()`.
#[test]
fn kotlin_reads_java_instance_getters_by_kotlins_property_names() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/J.java",
        "package p;
         public class J {
             public String getURL() { return \"\"; }
             public String getHTMLText() { return \"\"; }
             public String getURLs() { return \"\"; }
             public int getX() { return 0; }
             public boolean isOK() { return true; }
             public static String getStat() { return \"\"; }
             public void getVoid() {}
             public int getInner() { return 0; }
             public static class Inner { public static final int CONST = 1; }
         }",
        vlie_salsa::Language::Java,
    );
    let (reads, _) = db.add_file_at(
        "/w/q/Reads.kt",
        "package q
         import p.J
         fun f(j: J): Int {
             val a: String = j.url
             val b: String = j.htmlText
             val c: String = j.urLs
             val d: Boolean = j.isOK
             return j.x + j.inner + J.Inner.CONST
         }",
        vlie_salsa::Language::Kotlin,
    );
    let (static_read, _) = db.add_file_at(
        "/w/q/Static.kt",
        "package q
         import p.J
         fun s(): String = J.stat",
        vlie_salsa::Language::Kotlin,
    );
    let (void_read, _) = db.add_file_at(
        "/w/q/Void.kt",
        "package q
         import p.J
         fun v(j: J) { val y = j.void }",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let kinds = |file| -> Vec<_> {
        crate::infer_compat::type_diagnostics(db.db(), file)
            .iter()
            .map(|d| d.kind)
            .collect()
    };
    assert!(kinds(reads).is_empty(), "{:?}", kinds(reads));
    // A static getter gives no property, so `J.stat` is unresolved, as
    // kotlinc reports it (REQ-9948).
    assert_eq!(
        kinds(static_read),
        [vlie_diagnostics::DiagnosticKind::KUnresolvedReference]
    );
    assert!(
        kinds(void_read).contains(&vlie_diagnostics::DiagnosticKind::KUnresolvedReference),
        "{:?}",
        kinds(void_read)
    );
}

/// Asserts that `type_diagnostics` reports exactly `expected` on `file`.
fn assert_kinds(
    db: &TestDb,
    file: vlie_salsa::SourceFile,
    expected: &[vlie_diagnostics::DiagnosticKind],
) {
    let diagnostics = crate::infer_compat::type_diagnostics(db.db(), file);
    let kinds: Vec<_> = diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, expected, "{diagnostics:?}");
}

/// REQ-9913: a Java method reference to a Kotlin top-level function finds
/// it on the facade at its JVM arity, a variable-arity one at any, and one
/// whose arity no function of the name has reports J08010, as javac 25 does
/// on the same sources compiled against kotlinc's classes.
#[test]
fn java_method_references_reach_kotlin_top_level_functions() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Box.kt",
        "package p
         fun twice(x: Int) = x * 2
         fun total(vararg xs: Int) = xs.sum()
         fun String.shout(): String = this
         @JvmName(\"plus2\") fun plus(a: Int, b: Int): Int = a + b",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.BoxKt;
         interface IntUnary { int apply(int x); }
         interface IntBinary { int apply(int a, int b); }
         interface StringUnary { String apply(String s); }
         class User {
             IntUnary twice = BoxKt::twice;
             IntBinary total = BoxKt::total;
             StringUnary shout = BoxKt::shout;
             IntBinary plus = BoxKt::plus2;
             IntBinary wrong = BoxKt::twice;
         }",
    );
    db.seal_workspace();
    assert_kinds(
        &db,
        java,
        &[vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable],
    );
}

/// REQ-9913: Java calls a Kotlin top-level function through the facade by
/// its JVM name, an extension with its receiver as the first argument, so
/// the Kotlin name of a `@JvmName` function finds nothing (J06005).
#[test]
fn java_calls_kotlin_top_level_functions_by_their_jvm_names() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Box.kt",
        "package p
         fun String.shout(): String = this
         fun <T> T.twin(): List<T> = listOf(this, this)
         @JvmName(\"sum2\") fun sum(a: Int, b: Int): Int = a + b
         @JvmOverloads fun pad(s: String, width: Int = 4, fill: Char = ' '): String = s",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import java.util.List;
         import p.BoxKt;
         class User {
             int f() {
                 List<String> twins = BoxKt.twin(\"y\");
                 String one = BoxKt.pad(\"a\");
                 String two = BoxKt.pad(\"a\", 2);
                 String three = BoxKt.pad(\"a\", 2, '-');
                 String loud = BoxKt.shout(\"x\");
                 return BoxKt.sum2(1, 2);
             }
             int g() {
                 return BoxKt.sum(1, 2);
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(
        &db,
        java,
        &[vlie_diagnostics::DiagnosticKind::UnresolvedMethod],
    );
}

/// ADR-0439: a Kotlin top-level function a Java static import names is a
/// static method of its facade, so an extension takes its receiver first and
/// a `@JvmOverloads` one each of its arities.
#[test]
fn java_static_import_of_kotlin_top_level_function_is_its_facade_method() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Utils.kt",
        "package p
         fun String.assertAt(line: Int, col: Int) {}
         @JvmOverloads fun pad(s: String, width: Int = 4): String = s",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import static p.UtilsKt.assertAt;
         import static p.UtilsKt.pad;
         class User {
             void f() {
                 assertAt(\"node\", 1, 2);
                 String one = pad(\"a\");
                 String two = pad(\"a\", 2);
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(&db, java, &[]);
}

/// SPC-0500: a Java call meets the JVM method kotlinc writes for a Kotlin
/// member, so a `Box<Any?>` parameter takes a `Box<Object>`, a `vararg` one
/// takes an array, and a `suspend` function takes its continuation last and
/// returns `Object`, as micronaut's `KotlinInterceptedMethodImpl` calls
/// them.
#[test]
fn java_calls_the_jvm_signature_of_a_kotlin_member() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/kotlin/coroutines/Continuation.kt",
        "package kotlin.coroutines
         interface Continuation<in T>",
        vlie_salsa::Language::Kotlin,
    );
    db.add_file_at(
        "/w/p/Helper.kt",
        "package p
         import java.util.concurrent.CompletionStage
         class Box<T>(val value: T)
         class Holder(private val box: Box<Any?>) {
             fun join(vararg names: String): String = \"\"
         }
         object Helper {
             @JvmStatic
             suspend fun handle(result: CompletionStage<*>, flag: Boolean): Any? = null
         }",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import java.util.concurrent.CompletionStage;
         import kotlin.coroutines.Continuation;
         import p.Box;
         import p.Helper;
         import p.Holder;
         class User {
             Object f(Box<Object> box, CompletionStage<?> stage, Continuation<? super Object> c) {
                 Holder holder = new Holder(box);
                 String one = holder.join(new String[] {\"a\"});
                 String two = holder.join(\"a\", \"b\");
                 return Helper.handle(stage, true, c);
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(&db, java, &[]);
}

/// ADR-0439: a `@JvmOverloads` member function of a Kotlin class is one JVM
/// method per arity to Java, each without the last defaulted parameters, so
/// `helper.with(c)` applies; a defaulted parameter without the annotation
/// stays required (J11001).
#[test]
fn java_calls_kotlin_member_jvm_overloads_by_arity() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Helper.kt",
        "package p
         class Helper {
             @JvmOverloads fun with(count: Int, prefix: String = \"\", depth: Int = 0): Helper = this
             fun plain(count: Int, prefix: String = \"\"): Helper = this
         }",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.Helper;
         class User {
             Helper f(Helper h) {
                 Helper one = h.with(1);
                 Helper two = h.with(1, \"x\");
                 Helper three = h.with(1, \"x\", 2);
                 return h.plain(1, \"x\");
             }
             Helper g(Helper h) {
                 return h.plain(1);
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(
        &db,
        java,
        &[vlie_diagnostics::DiagnosticKind::InvalidArgumentCount],
    );
}

/// REQ-9913: the files of a `@file:JvmMultifileClass` are one facade class
/// to Java, so a call, an accessor, a constant and a method reference reach
/// every file's declarations.
#[test]
fn java_sees_every_part_of_a_kotlin_multi_file_facade() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/A.kt",
        "@file:JvmName(\"Utils\")
         @file:JvmMultifileClass
         package p
         fun one(): Int = 1
         const val LIMIT: Int = 3",
        vlie_salsa::Language::Kotlin,
    );
    db.add_file_at(
        "/w/p/B.kt",
        "@file:JvmName(\"Utils\")
         @file:JvmMultifileClass
         package p
         fun two(): Int = 2
         var count: Int = 0
         const val MAX: Int = 9",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import java.util.function.IntSupplier;
         import p.Utils;
         class User {
             int f() {
                 Utils.setCount(Utils.getCount() + 1);
                 IntSupplier two = Utils::two;
                 return Utils.one() + Utils.two() + Utils.LIMIT + Utils.MAX + two.getAsInt();
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(&db, java, &[]);
}

/// A class keeps the type index's slot from a facade of the same name
/// whichever file the workspace lists first.
#[test]
fn a_class_keeps_its_name_from_a_facade_listed_before_it() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Helpers.kt",
        "@file:JvmName(\"Shared\")
         package p
         fun helper(): Int = 1",
        vlie_salsa::Language::Kotlin,
    );
    db.add_file_at(
        "/w/p/Shared.java",
        "package p;
         public class Shared { public static int real() { return 2; } }",
        vlie_salsa::Language::Java,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.Shared;
         class User { int f() { return Shared.real(); } }",
    );
    db.seal_workspace();
    assert_kinds(&db, java, &[]);
}

/// BUG-0827, REQ-9915: Kotlin resolves a source top-level function or
/// property from its own file, its package, an explicit import and a star
/// import, and a private one only in its own file.
#[test]
fn kotlin_resolves_source_top_level_declarations_across_files() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Box.kt",
        "package p
         fun top(): Int = 1
         var version: String = \"1\"
         private fun hidden(): Int = 2
         fun sameFile(): Int = top() + hidden() + version.length",
        vlie_salsa::Language::Kotlin,
    );
    let (same_package, _) = db.add_file_at(
        "/w/p/Use.kt",
        "package p
         fun other(): Int = top() + version.length",
        vlie_salsa::Language::Kotlin,
    );
    let (by_name, _) = db.add_file_at(
        "/w/q/ByName.kt",
        "package q
         import p.top
         import p.version
         fun named(): Int = top() + version.length",
        vlie_salsa::Language::Kotlin,
    );
    let (on_demand, _) = db.add_file_at(
        "/w/r/Star.kt",
        "package r
         import p.*
         fun starred(): Int = top() + version.length",
        vlie_salsa::Language::Kotlin,
    );
    let (private_use, _) = db.add_file_at(
        "/w/p/Private.kt",
        "package p
         fun peek(): Int = hidden()",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let kinds = |file| -> Vec<_> {
        crate::infer_compat::type_diagnostics(db.db(), file)
            .iter()
            .map(|d| d.kind)
            .collect()
    };
    for file in [same_package, by_name, on_demand] {
        assert!(kinds(file).is_empty(), "{:?}", kinds(file));
    }
    // Found, and reported as kotlinc reports it: private in its file.
    assert_eq!(
        kinds(private_use),
        [vlie_diagnostics::DiagnosticKind::KInvisibleReference]
    );
}

/// REQ-9914: Java reads a Kotlin primitive array, which already denotes the
/// JVM primitive array kotlinc writes, as `int[]` for `IntArray`, and
/// `Nothing?` as `Void`, as javac 25 accepts the same sources compiled
/// against kotlinc's classes.
#[test]
fn java_reads_kotlin_primitive_arrays_as_jvm_primitive_arrays() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/K.kt",
        "package p
         class K {
             fun ints(): IntArray = intArrayOf(1)
             fun longs(): LongArray = longArrayOf(1)
             fun bools(): BooleanArray = booleanArrayOf(true)
             fun chars(): CharArray = charArrayOf('a')
             fun nothing(): Nothing? = null
         }",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.K;
         class J {
             int f() {
                 int[] a = new K().ints();
                 long[] b = new K().longs();
                 boolean[] c = new K().bools();
                 char[] d = new K().chars();
                 Void e = new K().nothing();
                 return a.length + b.length + c.length + d.length;
             }
         }",
    );
    db.seal_workspace();
    assert_kinds(&db, java, &[]);
}

/// REQ-9913: a Java call of a Kotlin top-level function at an arity it
/// doesn't declare finds the function and reports it inapplicable (J11001),
/// as javac 25 reports `cant.apply.symbol`, not a missing symbol.
#[test]
fn java_facade_call_at_a_wrong_arity_is_inapplicable() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/p/Box.kt",
        "package p
         fun helper(): Int = 1",
        vlie_salsa::Language::Kotlin,
    );
    let (java, _) = db.add_java(
        "package q;
         import p.BoxKt;
         class J { int f() { return BoxKt.helper(1); } }",
    );
    db.seal_workspace();
    assert_kinds(
        &db,
        java,
        &[vlie_diagnostics::DiagnosticKind::InvalidArgumentCount],
    );
}

#[test]
fn java_call_inheriting_two_methods_of_one_name_types_a_lambda_once() {
    // A call through a receiver once typed each inherited `build` it tried
    // and dropped the diagnostics of every one but the best by index range,
    // while attributing the lambda again against another parameter type
    // removed the lambda's own diagnostics from the same list, so the range
    // ran past its end and the drain panicked. The call selects once now,
    // and the ambiguity javac reports is all inference reads. The test
    // database has no JDK, so the file declares the types it names.
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); }
         interface Name2 {}
         interface Count2 { int intValue(); }
         interface Response2 {}
         interface GetResponse2 extends Response2 {}
         interface Builder2 { <X> Response2 build(Fn<Name2, X> f); }
         interface Sdk2<T, U> { <X> T build(Fn<U, X> f); }
         interface GetBuilder2 extends Builder2, Sdk2<GetResponse2, Count2> {}
         class Use2 {
           GetResponse2 run(GetBuilder2 b) {
             return b.build(s -> { s.intValue(); s.zz(); return 0; });
           }
         }",
    );
    db.seal_workspace();
    let kinds: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(
        kinds.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "{kinds:?}"
    );
}

#[test]
fn java_local_class_method_parameter_takes_its_declared_type() {
    // A local class's method read its parameter types from the method that
    // declares the class, which has none here, so `s` was left untyped and
    // every call on it was a false J06005.
    let (mut db, sf) = TestDb::single_java(
        "class C {
           void m() {
             class Local {
               void param(String s) { s.length(); }
             }
           }
         }",
    );
    db.seal_workspace();
    let kinds: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(
        !kinds.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "a call on a local-class method's parameter must resolve: {kinds:?}"
    );
}

#[test]
fn java_bound_reference_to_a_local_classs_own_method_sam_converts() {
    // A local class's own method has no `DeclProvider` entry (`ItemTree`
    // never descends into a method body), so `type::methodReference`
    // collapsed to bare `Object` instead of its real signature, and
    // `Fn2.of`'s own type parameters — bound from that signature — never got
    // a real argument (vavr's `Function1.of(type::methodReference)`-shaped
    // false positive, `type` a local class).
    let (mut db, sf) = TestDb::single_java(
        "interface Fn2<A, B> { B apply(A a); }
         class Holder {
           static <T1, R> Fn2<T1, R> of(Fn2<T1, R> methodReference) { return methodReference; }
           void f() {
             class Ty {
               Object methodReference(Object o1) { return null; }
             }
             final Ty ty = new Ty();
             of(ty::methodReference);
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "a bound reference to a local class's own method must SAM-convert: {diags:?}"
    );
}

#[test]
fn java_declared_bound_containing_error_from_an_unresolved_receiver_is_not_a_real_bound() {
    // `withSeq()`'s own `V` has no declared bound at all — a real receiver in
    // that position resolves standalone (§18.4) and, unconstrained, is left
    // `Error` (invariant 1). `empty()`'s own `V2 extends V` then substitutes
    // that `Error` into its declared bound, and pushing `Error` there as a
    // genuine upper bound failed resolution outright — instead of leaving
    // `V2` uninformed by it, the way a variable with no bound at all already
    // is (vavr's `HashMultimap.withSeq().empty()`-shaped false positive).
    let (mut db, sf) = TestDb::single_java(
        "class Builder<V> {
           <K, V2 extends V> Box<K, V2> empty() { return null; }
         }
         class Box<K, V2> {}
         class Holder {
           static <V> Builder<V> withSeq() { return null; }
           Box<Integer, String> f() {
             return withSeq().empty();
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "an Error-tainted declared bound must not fail resolution: {diags:?}"
    );
}

#[test]
fn java_explicit_primitive_lambda_parameter_is_compatible_with_the_boxed_declared_one() {
    // §15.27.3: an explicitly-typed lambda parameter (and, by the same rule,
    // a method reference's own declared parameter) is compatible with the
    // function type's parameter when one is primitive and the other its
    // boxed wrapper. `(int x) -> …` implements `Function<Integer, R>`; a
    // method reference whose own parameter is `long` implements
    // `Function<? super Integer, R>` the same way, `Integer` unboxing then
    // widening to `long` (vavr's `.map(PrimeNumbers::factorization)`-shaped
    // false positive, `factorization(long)` mapped over a `Stream<Integer>`).
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); }
         class Box<T> {
           <U> Box<U> map(Fn<? super T, ? extends U> f) { return null; }
           static long widen(long n) { return n; }
           void f(Box<Integer> b) {
             b.map(Box::widen);
             b.map((int x) -> x + 1);
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "an explicit primitive lambda/method parameter must not report an inference failure: {diags:?}"
    );
}

#[test]
fn java_overload_is_not_applicable_via_an_unsatisfiable_type_argument_equality() {
    // vavr's `Seq<T> extends PartialFunction<Integer, T>`, so `List<Month>`
    // (a `Seq<Month>`) genuinely projects onto `Function1<Integer, Month>` —
    // and `forr(List<T1>, Function1<? super T1, List<T2>>)` needs that
    // projection's *return* position, `Month`, to equal its own declared
    // `List<T2>`. No `T2` makes that hold, but an equality between two
    // different declared bases had no reduction rule at all and was
    // silently deferred rather than found false, so the call read as
    // ambiguous between this candidate and `forr(List<T1>, List<T2>)`.
    let (mut db, sf) = TestDb::single_java(
        "class Key {}
         class Month {}
         interface Fn<A, B> { B apply(A a); }
         interface PartialFn<A, B> extends Fn<A, B> {}
         interface Container<T> {}
         interface Seq<T> extends Container<T>, PartialFn<Key, T> {}
         class Box<T1, T2> {}
         class Api {
           static <T1, T2> Box<T1, T2> forr(Seq<T1> ts1, Seq<T2> ts2) { return null; }
           static <T1, T2> Box<T1, T2> forr(Seq<T1> ts1, Fn<? super T1, Seq<T2>> f) { return null; }
           static void g(Seq<Key> a, Seq<Month> b) {
             forr(a, b);
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 7, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "an argument's own functional supertype must not make an unrelated overload applicable: {diags:?}"
    );
}

#[test]
fn java_array_argument_selects_the_varargs_overload_as_most_specific() {
    // §15.12.2.2–5: an array passed where `of(T...)` takes its array and
    // `of(T)` takes one element is a phase-1 invocation of both; `of(T[])` is
    // more specific (it accepts no bare type variable), so `of(arr)` returns
    // `Arr<T>`. Preferring the fixed-arity declaration returned `Arr<T[]>`.
    let (mut db, sf) = TestDb::single_java(
        "class Arr<T> {
           static <T> Arr<T> of(T e) { return null; }
           static <T> Arr<T> of(T... es) { return null; }
           static <T> Arr<T> wrap(T[] arr) { return of(arr); }
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        2,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))
        .map(|t| crate::infer_compat::TypePrinter::new(db.db()).display_type(t));
    assert!(
        call_ty
            .as_deref()
            .is_some_and(|t| t.starts_with("Arr<") && !t.contains("Array")),
        "`of(arr)` must choose `of(T...)` and return `Arr<T>`, got {call_ty:?}"
    );
}

#[test]
fn java_call_wrong_arity_emits_invalid_argument_count() {
    // `add` takes 2; called with 1 → J11001. `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { static int add(int a, int b) { return a; } void f() { add(1); } }",
    );
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 0, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "calling a 2-arg method with 1 argument must emit J11001"
    );
}

#[test]
fn java_call_correct_arity_is_silent() {
    let (mut db, sf) = TestDb::single_java(
        "class T { static int add(int a, int b) { return a; } void f() { add(1, 2); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "a correctly-sized call must not emit J11001"
    );
}

#[test]
fn java_enum_receiver_call_resolves_inherited_object_method_over_sibling_static() {
    // JLS 8.9: a Java `enum` implicitly extends `java.lang.Enum` (itself
    // extending `Object`), so `o.hashCode()` on an enum-typed receiver must
    // resolve to the inherited zero-arg `Object.hashCode()`. With `Origin`'s
    // implicit supertype missing, member lookup on `Origin` (and its empty
    // supertype chain) failed, and the scope-based fallback matched the
    // unrelated, lexically-visible `static int hashCode(Origin)` declared in
    // the *enclosing* class `T` instead — misreporting a 0-vs-1 arity
    // mismatch (J11001). `T` is top-level item 1 (after `enum Origin`); `f`
    // is member 1 (after the static `hashCode` helper).
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode() { return 0; } }");
    db.add_java("package java.lang; public class Enum extends Object {}");
    let (sf, _) = db.add_java(
        "enum Origin { FOO, BAR } \
         class T { static int hashCode(Origin o) { return 0; } \
                   int f(Origin o) { return o.hashCode(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "an enum receiver's `.hashCode()` must resolve to inherited Object.hashCode, \
         not misfire J11001 against a same-named sibling static overload"
    );
}

#[test]
fn java_call_correct_arity_wrong_type_does_not_emit_arity_count() {
    // Right count, wrong type: J11001 is about counts, so it must stay silent
    // here (a type-mismatch diagnostic would own this case). `f` is member 1
    // of `T` (top-level item 2, after `A` and `B`).
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} class T { static void g(A a) {} void f(B b) { g(b); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "a same-arity type mismatch must not emit J11001"
    );
}

#[test]
fn java_anonymous_class_argument_carries_its_declared_interface_type_argument() {
    // `POJOPropertyBuilder`-shaped repro: `new WithMember<Access>() { ... }`
    // (anonymous, implementing a *nested* interface with an explicit type
    // argument) passed alongside `Access.AUTO` to `<T> T
    // fromMemberAnnotationsExcept(WithMember<T> func, T defaultValue)`. Both
    // arguments agree on `T = Access`, so this must type cleanly — but an
    // anonymous class has no `DeclProvider` of its own (it is a lowering-time
    // `AnonymousClassInfo`, not a class-file member), and resolving only its
    // declared clause's bare *name* to a `TypeId` — dropping the written
    // `<Access>` — made the constraint solver see the first argument as
    // implementing raw, unparameterized `WithMember`, contributing nothing
    // to `T`; combined with an unrelated top-level `Access`-named collision
    // this shape also exercises (see the next test), that alone was still
    // not the full jackson bug, but is the narrower defect this pins:
    // `WithMember`'s own type argument must reach the solver at all (issue
    // #327).
    //
    // Top-level items: `Access`=0, `Member`=1, `WithMember`=2, `Outer`=3.
    // `f` is member 1 of `Outer` (after `fromMemberAnnotationsExcept`).
    let (mut db, sf) = TestDb::single_java(
        "class Access { static final Access AUTO = new Access(); } \
         class Member {} \
         interface WithMember<T> { T withMember(Member m); } \
         class Outer { \
             <T> T fromMemberAnnotationsExcept(WithMember<T> func, T defaultValue) { return defaultValue; } \
             Access f() { \
                 return fromMemberAnnotationsExcept(new WithMember<Access>() { \
                     public Access withMember(Member m) { return null; } \
                 }, Access.AUTO); \
             } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "an anonymous WithMember<Access> and a plain Access argument must \
         agree on T = Access, got {diags:?}"
    );
}

#[test]
fn java_anonymous_class_interface_resolves_through_its_enclosing_class_not_a_same_named_sibling() {
    // The full `POJOPropertyBuilder` shape: the anonymous class implements a
    // `WithMember` declared *inside* the same enclosing class (`Outer`), and
    // an unrelated top-level type of the identical simple name is also
    // visible in scope. JLS §6.5.5.1's lexical walk must find the lexically
    // nearer, enclosing-class-nested `WithMember` first — resolving the
    // anonymous class's declared clause without that enclosing-class context
    // instead fell through to ordinary import-based lookup and found the
    // unrelated top-level `WithMember`, so the constraint solver projected
    // the anonymous instance onto the wrong interface entirely and never
    // found its real `WithMember<Access>` parameterization (issue #327).
    //
    // Top-level items: `WithMember`=0 (the unrelated sibling), `Access`=1,
    // `Member`=2, `Outer`=3. `f` is member 1 of `Outer` (after
    // `fromMemberAnnotationsExcept`); `Outer`'s own nested `WithMember` is
    // member 0.
    let (mut db, sf) = TestDb::single_java(
        "interface WithMember {} \
         class Access { static final Access AUTO = new Access(); } \
         class Member {} \
         class Outer { \
             private interface WithMember<T> { T withMember(Member m); } \
             <T> T fromMemberAnnotationsExcept(WithMember<T> func, T defaultValue) { return defaultValue; } \
             Access f() { \
                 return fromMemberAnnotationsExcept(new WithMember<Access>() { \
                     public Access withMember(Member m) { return null; } \
                 }, Access.AUTO); \
             } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "the anonymous class must resolve WithMember to Outer's own nested \
         interface, not the unrelated top-level one, got {diags:?}"
    );
}

#[test]
fn java_wildcard_receiver_captures_to_the_type_parameters_declared_bound() {
    // JLS §5.1.10 capture conversion: a member reached through `Holder<?>` sees
    // the wildcard captured to a variable bounded by `E`'s own declared bound
    // (`Enum<E>`), not to `Object` — collapsing `?` to `Object` erases exactly
    // the guarantee a bounded parameter exists to make.
    //
    // This pins a source declaration. A class-file declaration takes the
    // same capture, which jackson's `ClassUtil.findEnumType(EnumSet<?> s) {
    // findEnumType(s.iterator().next()) }` needs; that half is corpus-verified
    // only, because `TestDb` has no way to declare a `DeclOrigin::Bytecode`
    // type.
    //
    // Asserts the resolved *type* rather than the absence of a diagnostic: an
    // unresolved receiver is silent too, so "no J11002" would pass for the
    // wrong reason. The call's type is the receiver's capture itself
    // (ADR-0610), whose upper bound is the one asserted.
    //
    // Top-level items: Enum=0, Holder=1, T=2; `f` is member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Enum<E> {} \
         class Holder<E extends Enum<E>> { E head() { return null; } } \
         class T { Enum<?> f(Holder<?> h) { return h.head(); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id));
    assert!(
        call_ty.is_some_and(|t| matches!(t.kind(db.db()), TypeKind::Captured { .. })),
        "`h.head()` has the receiver's capture as its type"
    );
    let name = call_ty
        .map(|t| t.capture_upper_bound(db.db()))
        .and_then(|t| match t.kind(db.db()) {
            TypeKind::Applied { base, .. } => base.fqn(db.db()).class_path.last().cloned(),
            _ => None,
        });
    assert_eq!(
        name.as_deref(),
        Some("Enum"),
        "`h.head()` on a `Holder<?>` receiver must capture the wildcard to \
         `E`'s declared bound `Enum<E>` (§5.1.10), not collapse it to Object"
    );
}

#[test]
fn java_wildcard_receiver_captures_before_walking_to_the_declaring_supertype() {
    // JLS §4.10.2: `h.head()` on a `Holder<?>` receiver, where `head` is
    // declared on the *unbounded* supertype `Coll<E>`, must see the wildcard
    // captured to `Holder`'s own bound `Enum<E>`. Capturing after the walk
    // consulted `Coll`'s `E` instead and answered `Object`. This is the
    // source-side shape of jackson's `EnumSet<?>.iterator()`, whose `iterator`
    // is declared on `AbstractCollection<E>`.
    //
    // Top-level items: Enum=0, Coll=1, Holder=2, T=3; `f` is member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Enum<E> {} \
         class Coll<E> { E head() { return null; } } \
         class Holder<E extends Enum<E>> extends Coll<E> {} \
         class T { Enum<?> f(Holder<?> h) { return h.head(); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id));
    assert!(
        call_ty.is_some_and(|t| matches!(t.kind(db.db()), TypeKind::Captured { .. })),
        "`h.head()` has the receiver's capture as its type"
    );
    let name = call_ty
        .map(|t| t.capture_upper_bound(db.db()))
        .and_then(|t| match t.kind(db.db()) {
            TypeKind::Applied { base, .. } => base.fqn(db.db()).class_path.last().cloned(),
            _ => None,
        });
    assert_eq!(
        name.as_deref(),
        Some("Enum"),
        "`h.head()` through `Holder<?>` must carry `Holder`'s bound `Enum<E>` \
         into `Coll<E>`, not collapse to Object"
    );
}

#[test]
fn java_field_access_that_resolves_to_nothing_stays_error_instead_of_object() {
    // `R`'s supertype did not resolve, so `noSuchField` might well be inherited
    // from it — J06006 correctly stays silent. But the access must not then be
    // *typed* as `Object`: that turns a missing fact into a wrong one, and the
    // assignment check reports the nonsensical "'Object' cannot be converted to
    // 'int'" when the real problem is a field nobody could find. lombok's
    // `int pS = source.get().sourceStart;` — `get()` returning an unbounded type
    // parameter bound to an off-classpath `org.eclipse.jdt` type — is this shape.
    let (mut db, sf) = TestDb::single_java(
        "class R extends Missing {}
         class T {
           int f(R r) { int x = r.noSuchField; return x; }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "an unresolvable field access is unknown, not an Object: {diags:?}"
    );
}

#[test]
fn java_conditional_mixing_a_primitive_and_its_wrapper_unboxes_instead_of_lubbing_to_object() {
    // JLS §15.25 Table 15.25-A: a conditional with one `boolean` operand and
    // one `Boolean` operand is a *boolean conditional expression* — the wrapper
    // unboxes and the result type is `boolean`. The classification comes from
    // the operand types alone, not from the target type, so it has to hold in a
    // local-variable initializer exactly as it does in a return position.
    //
    // Treating the pair as a reference conditional found no common supertype
    // and produced `Object`, so lombok's
    // `boolean doNotUseGetters = … ? ann.doNotUseGetters() : configuration;`
    // reported J08001 "'Object' cannot be converted to 'boolean'". The return
    // position happened to be right only because its target type drove the
    // conversion.
    // `java.lang.Boolean` has to be a real declaration for this to bite: an
    // unresolved wrapper is `Error`, which the error-taint guard suppresses.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Boolean {}");
    let (sf, _) = db.add_java(
        "class Boxes {
           boolean f(Boolean configured, boolean explicit) {
             boolean x = configured == null ? explicit : configured;
             return x;
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "boolean/Boolean is a boolean conditional, not a reference LUB: {diags:?}"
    );
}

#[test]
fn java_bitwise_or_of_unresolved_operands_stays_error_instead_of_boolean() {
    // JLS §15.22: `&`/`|`/`^` is the boolean-logical operator when both
    // operands are boolean and the bitwise integer operator when both are
    // integral — the result type is a function of the operand types. With an
    // operand whose type is unknown the result is unknown too, so defaulting to
    // `boolean` invents a fact (lombok's
    // `ClassFileConstants.AccInterface | ClassFileConstants.AccEnum`, with
    // `org.eclipse.jdt` off the classpath, typed `boolean` and was then reported as
    // the wrong argument for a `long` parameter).
    let (mut db, sf) = TestDb::single_java(
        "class Repro {
           long flags() { return Flags.A | Flags.B; }
         }",
    );
    db.seal_workspace();
    let ty = only_binary_op_type(&db, sf, 0, 0).expect("the binary operation should be typed");
    assert!(
        matches!(ty.kind(db.db()), TypeKind::Error),
        "`|` over unresolved operands must stay Error, got {:?}",
        ty.kind(db.db())
    );
}

#[test]
fn java_call_on_an_unresolved_receiver_does_not_bind_an_enclosing_class_method() {
    // JLS §15.12.1: a method invocation with an explicit receiver searches the
    // *receiver's* type, never the enclosing class's scope. When the receiver's
    // type failed to resolve there is no type to search, and falling through to
    // the unqualified tower bound `tb.isClass()` to the enclosing class's own
    // `static isClass(EclipseNode)` — lombok's `EclipseHandlerUtil`, with
    // `org.eclipse.jdt`'s `TypeBinding` off the classpath — and then reported J11001
    // for that unrelated method's arity.
    let (mut db, sf) = TestDb::single_java(
        "class Caller {
           static boolean isClass(Object node) { return true; }
           boolean m(Binding tb) { return tb.isClass(); }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "a call on an unresolved receiver must not bind an unrelated enclosing method: {diags:?}"
    );
    // ...and it must not report the method missing either. Whether the method
    // exists is exactly what an unknown receiver cannot establish, so J06005
    // here would swap one invented fact for another — vavr's
    // `obj -> type.isAssignableFrom(obj.getClass())` (an unconstrained lambda
    // parameter) is the shape that made this a cascade across the corpus.
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "a call on an unresolved receiver must stay silent, not cascade: {diags:?}"
    );
    let ty = only_call_type(&db, sf, 0, 1).expect("the call should be typed");
    assert!(
        matches!(ty.kind(db.db()), TypeKind::Error),
        "a call on an unresolved receiver stays unknown, got {:?}",
        ty.kind(db.db())
    );
}

/// The type recorded for the only call in the `member`-th member of the
/// `top_level`-th item.
fn only_call_type<'db>(
    db: &'db TestDb,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member: u32,
) -> Option<Type<'db>> {
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    bwsm.body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))
}

/// The type recorded for the only binary operation in the `member`-th member of
/// the `top_level`-th item.
fn only_binary_op_type<'db>(
    db: &'db TestDb,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member: u32,
) -> Option<Type<'db>> {
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    bwsm.body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::BinaryOp { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))
}

fn class_name<'db>(db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> Option<String> {
    match t.kind(db) {
        TypeKind::Applied { base, .. } => base.fqn(db).class_path.last().map(|s| s.to_string()),
        _ => None,
    }
}

/// The type recorded for the only call in the `member`-th member of the
/// `top_level`-th item, as (class name, first type argument's class name).
fn only_call_type_names(
    db: &TestDb,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member: u32,
) -> Option<(String, Option<String>)> {
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))?;
    let first_arg = match ty.kind(db.db()) {
        TypeKind::Applied { args, .. } => args
            .first()
            .and_then(type_arg_inner)
            .and_then(|t| class_name(db.db(), t)),
        _ => None,
    };
    Some((class_name(db.db(), ty)?, first_arg))
}

#[test]
fn java_statement_position_call_takes_no_target_from_the_method_return_type() {
    // JLS §15.12: only an assignment or invocation context gives a call a
    // target, and a statement is neither. The whole body used to be walked
    // under `ctx.return_ty`, an inference variable unified with each returned
    // value — so once the early `return false;` has bound it, the
    // statement-position `id(s);` saw `boolean` as its target, and `X` was
    // least-upper-bounded against it instead of solved from the argument. That
    // is jackson's `_fixAccess` J10003 in `boolean verifyNonDup(…)`, whose
    // leaked `Boolean` came from exactly such an earlier `return`.
    //
    // Top-level items: Base=0, Sub=1, T=2; `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Base {} class Sub extends Base {} \
         class T { static <X extends Base> X id(X x) { return x; } \
                   boolean f(Sub s, boolean c) { \
                     if (c) { return false; } \
                     id(s); \
                     return true; } }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 2, 1)
            .map(|(c, _)| c)
            .as_deref(),
        Some("Sub"),
        "a statement-position `id(s)` must be solved from its argument alone"
    );
}

#[test]
fn java_cast_operand_takes_no_target_from_the_cast_context() {
    // JLS §15.12: a cast is not a poly context for a method invocation. The
    // operand of `(Base) id(s)` used to inherit the target of whatever
    // encloses the cast — here the local declaration's `Base` — and `X` was
    // least-upper-bounded against it into `Base` instead of solved as `Sub`.
    // This is the shape of jackson's `Map<?, ?> result = (Map<?, ?>)
    // readValue(…)`. (`Object` would not show it: the matcher discards an
    // `Object` target as carrying no information.)
    //
    // Top-level items: Base=0, Sub=1, T=2; `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Base {} class Sub extends Base {} \
         class T { static <X extends Base> X id(X x) { return x; } \
                   void f(Sub s) { Base b = (Base) id(s); } }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 2, 1)
            .map(|(c, _)| c)
            .as_deref(),
        Some("Sub"),
        "a cast operand `id(s)` must be solved from its argument alone"
    );
}

#[test]
fn java_return_value_keeps_the_method_return_type_as_its_target() {
    // JLS §14.17: a `return` value is in an assignment context whose target is
    // the method's declared return type. It used to get `ctx.return_ty`
    // instead — an inference variable unified with each returned value, so
    // unbound before the first `return` (here, leaving `X` unsolved) and, after
    // one, holding whatever that `return` produced. The return-target stack
    // carries the declared type.
    //
    // Top-level items: Sub=0, Box=1, T=2; `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Sub {} class Box<Y> {} \
         class T { static <X> Box<X> make() { return null; } \
                   Box<Sub> f() { return make(); } }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 2, 1),
        Some(("Box".to_string(), Some("Sub".to_string()))),
        "`return make()` must still solve `X` from the method's return type"
    );
}

#[test]
fn java_return_target_bounds_a_bare_type_parameter_from_above() {
    // JLS §18.5.2.1: a call's return type is *compatible* with its target, so
    // the declared return type `Top` only bounds `X` from above; `X` is still
    // solved from the argument. Guards this change's own consequence: once a
    // `return` value takes the declared return type as its target, a target
    // read as an equality pins `X` to `Top` — wider than `X extends Base`
    // allows — which is rxjava's
    // `return flowable.subscribeWith(new PerfConsumer(bh))` shape.
    //
    // Top-level items: Top=0, Base=1, Sub=2, T=3; `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Top {} class Base extends Top {} class Sub extends Base {} \
         class T { static <X extends Base> X id(X x) { return x; } \
                   Top f(Sub s) { return id(s); } }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 3, 1)
            .map(|(c, _)| c)
            .as_deref(),
        Some("Sub"),
        "`return id(s)` in an `Object` method must solve `X` from the argument"
    );
}

#[test]
fn java_yield_value_keeps_the_switch_expression_target() {
    // As for `return`: a switch arm's body is a block, so a `yield` value
    // takes the switch expression's own target from the yield-target stack.
    //
    // Top-level items: Sub=0, Box=1, T=2; `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class Sub {} class Box<Y> {} \
         class T { static <X> Box<X> make() { return null; } \
                   Box<Sub> f(int k) { \
                     Box<Sub> b = switch (k) { default -> { yield make(); } }; \
                     return b; } }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 2, 1),
        Some(("Box".to_string(), Some("Sub".to_string()))),
        "`yield make()` must still solve `X` from the switch expression's target"
    );
}

#[test]
fn java_bare_inherited_generic_field_two_hops_up_is_substituted() {
    // `wrapped` is declared two supertypes up (`Grand<N>`, inherited through
    // `Mid<N>`), typed by `Grand`'s own type parameter `N`. Bare `wrapped.foo()`
    // inside `Leaf extends Mid<Concrete>` must resolve `wrapped` as `Concrete`
    // (which declares a no-arg `foo()`), not the unsubstituted `N` — which
    // would fall through to the sibling `Grand.foo(Object)` and wrongly report
    // a 0-vs-1 arity mismatch (J11001). Top-level items: Concrete=0, Grand=1,
    // Mid=2, Leaf=3; `test` is member 0 of `Leaf`.
    let (mut db, sf) = TestDb::single_java(
        "class Concrete { void foo() {} } \
         abstract class Grand<N> { protected N wrapped; protected Object foo(Object x) { return x; } } \
         abstract class Mid<N> extends Grand<N> {} \
         class Leaf extends Mid<Concrete> { void test() { wrapped.foo(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "a bare inherited generic field two supertypes up must substitute the \
         enclosing type's actual argument, not fall through to a same-named \
         sibling method on an ancestor class"
    );
}

#[test]
fn java_single_candidate_type_mismatch_emits_argument_type_mismatch() {
    // `g` takes `A`, `b` is a `B`; one candidate, right arity, wrong type → J11003.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} class T { static void g(A a) {} void f(B b) { g(b); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 1);
    assert!(
        diags.contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch),
        "a single-candidate type mismatch must emit J11003"
    );
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "J11002 must not also fire for a single candidate"
    );
}

#[test]
fn java_generic_method_infers_type_param_from_arguments_implemented_interface() {
    // `<X> X unbox(Box<X> b)` called with a `StringBox` — a concrete,
    // non-generic class implementing `Box<String>` rather than a value of
    // `Box<X>` itself. `StringBox` has no type arguments of its own to zip
    // against `Box<X>`'s, so `X`'s binding only exists on `StringBox`'s
    // supertype chain (`parameterized_supertypes`), the same shape as
    // `ExecutorService.submit(Callable<T>)` called with a concrete
    // `Callable<List<StubEvent>>` implementor: without walking supertypes,
    // `X` falls back to `Object`, and using the result as a `String`
    // reports a spurious J08001 `TypeMismatch`.
    let (mut db, sf) = TestDb::single_java(
        "interface Box<T> {} class StringBox implements Box<String> {} \
         class T { static <X> X unbox(Box<X> b) { return null; } \
         void f(StringBox sb) { String s = unbox(sb); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "X must resolve to String via StringBox's Box<String> supertype, not fall back to Object"
    );
}

#[test]
fn java_call_receiver_does_not_inherit_the_calls_own_expected_type() {
    // vavr's `HashSet.zip` shape: `final HashSet<Tuple2<Object, Object>>
    // actual = empty().zip(empty());` — the *outer* declared type belongs to
    // the whole `.zip(...)` call, not to its receiver sub-expression
    // `empty()`. Before the fix, a call's receiver was scheduled for
    // evaluation without clearing the ambient expected-type frame, so it
    // inherited the *outer* call's own expected type — `empty()`'s own
    // unconstrained `<T> Box<T>` solved `T` against the outer `Box<Pair<
    // Object, Object>>` instead of leaving it unconstrained, nesting the
    // outer type one level deeper than real (`Box<Pair<Pair<Object,
    // Object>, ...>>`) and permanently mismatching the declared local.
    let (mut db, sf) = TestDb::single_java(
        "class Pair<A, B> {} \
         class Box<T> { \
         static <T> Box<T> empty() { return null; } \
         <U> Box<Pair<T, U>> zip(Box<U> that) { return null; } } \
         class T { void f() { Box<Pair<Object, Object>> actual = Box.empty().zip(Box.empty()); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "empty() (the receiver) must not inherit zip(...)'s own outer expected type"
    );
}

#[test]
fn java_generic_method_infers_type_param_from_a_nested_generic_supertype_argument() {
    // Same shape as the test above, but the implemented interface's own type
    // argument is itself parameterized (`Box<Bag<String>>`, matching
    // disruptor's `class Worker implements Callable<List<StubEvent>>` called
    // through `ExecutorService.submit(Callable<T>)`). Extracting `T`'s
    // binding from a supertype clause used to keep only the outer concrete
    // type (`Bag`) and silently drop its own nested type argument
    // (`String`), producing a raw `Bag` that then failed to match the
    // fully-parameterized `Bag<String>` declared elsewhere.
    let (mut db, sf) = TestDb::single_java(
        "interface Box<T> {} interface Bag<E> {} \
         class BagBox implements Box<Bag<String>> {} \
         class T { static <X> X unbox(Box<X> b) { return null; } \
         void f(BagBox bb) { Bag<String> xs = unbox(bb); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "X must resolve to the fully-parameterized Bag<String>, not a raw Bag"
    );
}

#[test]
fn java_bounded_overload_rejects_argument_the_bound_disallows() {
    // Two overloads share a name: `cloneNode(Box<T> node)` and
    // `cloneNode(T node)`, both `<T extends Node>` (the shape of
    // javaparser's `CloneVisitor.cloneNode`). Called with a `Box<Comment>`
    // argument, only the first overload is applicable — `Box<Comment>`
    // itself does not extend `Node`, so it can never bind the bare `T` of
    // the second. Overload applicability built each `T` as a placeholder
    // owned by a synthetic per-candidate `TypeId` that has no real
    // declaration for the subtype checker's bound lookup to find, so the
    // checker read the bound as an implicit, unconstrained `Object` and let
    // the second overload apply to anything — it then won and its own `T`
    // solved to the unrelated `Box<Comment>` argument type, rejected by its
    // own bound (J10003) and left unresolved (J08001 `TypeMismatch`) instead
    // of silently picking the one overload that was ever actually
    // applicable.
    let (mut db, sf) = TestDb::single_java(
        "class Node {} class Comment extends Node {} \
         class Box<T> { T get() { return null; } } \
         class V { \
         <T extends Node> T cloneNode(Box<T> node) { return null; } \
         <T extends Node> T cloneNode(T node) { return null; } \
         Comment f(Box<Comment> b) { Comment c = cloneNode(b); return c; } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "the Box<T> overload is the only applicable one and must resolve T = Comment cleanly, got {diags:?}"
    );
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "the bound-violating cloneNode(T) overload must not be selected at all, got {diags:?}"
    );
}

#[test]
fn java_lambda_param_infers_from_generic_sam_interfaces_own_type_param() {
    // `EventTranslator<T> { void translateTo(T event, long sequence); }`
    // assigned a lambda via `EventTranslator<Data> t = (event, sequence) -> ...` —
    // the SAM method's own declared parameter type names the *interface's*
    // type parameter (`T`), which `resolve_type_ref_impl` alone reads as
    // `Error` (not registered in the workspace type index). Without
    // substituting it from the interface's actual type argument (`Data`),
    // the lambda's `event` parameter fell back to a type with no `set`
    // member, and every call on it reported unresolved (J06005) — the exact
    // shape of disruptor's `EventTranslator<LongEvent>` lambdas.
    let (mut db, sf) = TestDb::single_java(
        "class Data { void set(int x) {} } \
         interface EventTranslator<T> { void translateTo(T event, long sequence); } \
         class T { void f() { EventTranslator<Data> t = (event, sequence) -> event.set(1); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "event must resolve to Data via EventTranslator<Data>, not fall back to a type without set()"
    );
}

#[test]
fn java_no_overload_applies_emits_no_applicable_overload() {
    // Two `f` overloads, neither applicable to `B` → J11002.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} class T { static void f(int x) {} static void f(A a) {} void g(B b) { f(b); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 2);
    assert!(
        diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "several inapplicable candidates must emit J11002"
    );
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch),
        "J11003 must not also fire when there are multiple candidates"
    );
}

#[test]
fn java_valid_overloaded_call_is_silent() {
    // `B extends A`, so `f(b)` resolves to `f(A)` — no call-application error.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B extends A {} class T { static void f(int x) {} static void f(A a) {} void g(B b) { f(b); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "a resolvable overloaded call must not emit any call-application diagnostic"
    );
}

#[test]
fn java_explicit_type_witness_resolves_a_nested_return_type_through_generic_static_method() {
    // vavr's `Either.<String, Integer> right(1).right()` shape: an explicit
    // type witness (`Foo.<L, R> of(...)`) on a generic static factory,
    // chained into a no-arg instance method whose return type is a *nested*
    // type of the factory's own declaring class (`RightProjection`, nested
    // in `Either`). Two separate gaps combined to fully break this: (1) the
    // call's own explicit type-witness arguments were never consulted at
    // all for solving the static method's type params — only inferred from
    // its regular arguments (which here name none of them) — so the
    // witness-only type parameter fell back to `Error`; (2) even with that
    // fixed, the *nested* return type's own resolution passed `None` for
    // its enclosing-class scope, so the nested-type lookup that needs it
    // never ran and the whole return type read as `Error` regardless.
    let (mut db, sf) = TestDb::single_java(
        "class Box<L, R> { \
         static <L, R> Box<L, R> of(R r) { return null; } \
         Inner<L, R> inner() { return null; } \
         final class Inner<L, R> { boolean isDefined() { return true; } } } \
         class T { void f() { boolean z = Box.<String, Integer> of(1).inner().isDefined(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "isDefined() must resolve through Box.<String, Integer> of(1).inner()'s nested return type"
    );
}

#[test]
fn java_call_with_an_unresolved_argument_is_not_reported_ambiguous() {
    // vavr's `assertThat(expr)` shape: `expr` itself fails to resolve
    // (`Type::Error`), and `assertThat` has several concrete-typed sibling
    // overloads (`assertThat(Boolean)`, `assertThat(Integer)`, …) alongside
    // a generic one. `Error` is vacuously applicable to *every* candidate
    // (its real type is unknown, so it can't be ruled out against any of
    // them) — none of the concrete siblings dominates another, so this
    // read as "N candidates all equally match" and spuriously reported
    // J11006, even though the unresolved argument already has its own
    // separate root-cause diagnostic and no real overload is in contention.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} \
         class T { void f(A a) {} void f(B b) {} void g() { f(unknownVar); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "an unresolved argument must not make an otherwise-unrelated overload set look ambiguous"
    );
}

#[test]
fn java_overload_with_an_unresolved_parameter_type_is_not_reported_ambiguous() {
    // The mirror of the unresolved-*argument* case above, and the shape behind
    // lombok's `isRecord(node)`: `isRecord(EclipseNode)` matches exactly while
    // the sibling `isRecord(TypeDeclaration)` names an `org.eclipse.jdt` type that is
    // off the classpath. That sibling's parameter is `Error`, which is
    // vacuously applicable to *every* argument, so the two read as "both match
    // equally" (§15.12.2.5 finds neither more specific) and J11006 fired on a
    // call with exactly one real candidate. §15.12.2's most-specific comparison
    // is only meaningful once every type it compares is known.
    let (mut db, sf) = TestDb::single_java(
        "class A {} \
         class T { void f(A a) {} void f(Unknown u) {} void g(A a) { f(a); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "an overload whose own parameter type is unresolved must not create an ambiguity"
    );
}

#[test]
fn java_redundant_interface_override_call_is_not_ambiguous() {
    // `Sub` redundantly re-declares `implements I`, an interface its
    // superclass `Base` already implements concretely — a legal, common Java
    // pattern. `get()` from within `Sub` must resolve to `Base.get()`
    // uniquely: `I.get()` and `Base.get()` share the exact same signature, so
    // they are the same member reached twice, not two competing overloads,
    // and must never emit J11006.
    let (mut db, sf) = TestDb::single_java(
        "interface I { int get(); } class Base implements I { public int get() { return 1; } } class Sub extends Base implements I { void f() { get(); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "an interface method and its superclass's concrete override of it, both reachable at the same supertype level, must not emit J11006"
    );
}

#[test]
fn java_public_overload_wins_over_earlier_private_one_with_own_generic_param() {
    // The shape of Jenkins's `hudson.util.RunList<R>`: two same-arity
    // overloads of `limit`, a *private* one taking the enclosing class's own
    // type parameter inside a generic argument (`CountingPredicate<R>`,
    // declared FIRST) and a *public* one taking a concrete `int` (declared
    // SECOND). Calling `h.limit(20)` on a `Holder<Object>` receiver — from a
    // *different file*, so Vlie's (file-scoped) private-visibility check can
    // actually observe the wrong pick — must resolve to the public `int`
    // overload, not the private one.
    //
    // Before the fix, the actual argument's own type — a bare `20` literal,
    // still `InferTy::IntLiteral` (not yet defaulted) at this point in the
    // walk — was folded to `Type::Error` for the applicability comparison
    // instead of its JLS default (`int`). `Error` is unconditionally
    // subtype/assignable-compatible with anything (the checker's own
    // deliberate leniency for genuinely unresolvable types), so *every*
    // same-arity candidate looked applicable and the first one in
    // declaration order won regardless of its actual parameter type — here,
    // the private candidate. `check_member_visible` then correctly, but
    // wrongly (given the wrong candidate), reported it as inaccessible
    // (J04001).
    let mut db = TestDb::new();
    db.add_java(
        "interface CountingPredicate<R> { boolean apply(int index, R input); } \
         class Holder<R> { \
         private Holder<R> limit(CountingPredicate<R> predicate) { return this; } \
         public Holder<R> limit(int n) { return this; } }",
    );
    let (sf, _) = db.add_java("class Caller { void f(Holder<Object> h) { h.limit(20); } }");
    db.seal_workspace();
    let diags = infer_diagnostics(db.db(), sf);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::InaccessibleMember),
        "h.limit(20) must resolve to the public limit(int) overload, not the private \
         limit(CountingPredicate<R>) one, got {diags:?}"
    );
}

#[test]
fn java_overload_candidate_own_class_type_param_is_substituted_not_dropped_to_error() {
    // A second, independent gap in the same disambiguation: a candidate's
    // own declared parameter type must resolve the *enclosing class's* type
    // parameter through the receiver's actual type argument, not just
    // through plain import lookup. A *private* overload declared FIRST
    // takes the class's own bare type parameter `R`; a *public* one declared
    // SECOND takes `int`. Receiver `Holder<Marker>` substitutes `R ->
    // Marker`, so the private `pick(R)` is genuinely inapplicable to an
    // `int` argument and the public `pick(int)` must be selected.
    //
    // Before the fix, the private candidate's bare `R` was resolved via the
    // context-free `resolve_type_ref_impl` (no notion of the enclosing
    // class's own type parameters), falling through to `Type::Error`
    // instead of substituting `Marker`. `Error` is unconditionally
    // compatible with anything, so the private candidate looked applicable
    // regardless of the actual (unrelated) argument type and won by
    // declaration order — reported inaccessible (J04001) instead of
    // resolving to the genuinely applicable public overload.
    let mut db = TestDb::new();
    db.add_java(
        "interface Marker {} \
         class Holder<R extends Marker> { \
         private Holder<R> pick(R value) { return this; } \
         public Holder<R> pick(int n) { return this; } }",
    );
    let (sf, _) = db.add_java("class Caller { void f(Holder<Marker> h) { h.pick(20); } }");
    db.seal_workspace();
    let diags = infer_diagnostics(db.db(), sf);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::InaccessibleMember),
        "h.pick(20) must resolve to the public pick(int) overload, not the private \
         pick(R) one, got {diags:?}"
    );
}

#[test]
fn java_array_passed_directly_to_vararg_param_is_silent() {
    // JLS §15.12.4.2: an actual array argument may be passed straight through
    // to a varargs parameter without wrapping — `f(arr)` for `void f(T...
    // xs)` is valid Java, not just `f(a, b, c)`. The array itself is never
    // assignable to the *element* type, so checking only the per-element
    // shape would report this call as having no applicable overload.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class T { static void f(A... xs) {} void g(A[] arr) { f(arr); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::InvalidArgumentCount),
        "passing an array directly to a vararg parameter must not emit any call-application diagnostic"
    );
}

#[test]
fn java_switch_case_resolves_a_cross_file_enum_constant() {
    // JLS §14.11.1: a classic `switch` case label on an enum-typed scrutinee
    // resolves its bare name against that enum type directly, not the
    // ordinary scope chain — including when the enum is declared in another
    // file, which the file-scoped `file_declares_enum_constant_named`
    // fallback (used for the *ordinary* bare-name path) can never see.
    let mut db = TestDb::new();
    db.add_java("enum ProducerType { SINGLE, MULTI }");
    let (sf, _) = db.add_java(
        "class T { void f(ProducerType p) { switch (p) { case SINGLE: break; case MULTI: break; } } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics(db.db(), sf);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedName),
        "a switch case naming another file's enum constant must not emit J06004, got {diags:?}"
    );
}

#[test]
fn java_switch_case_resolves_a_cross_file_nested_enum_returned_bare_by_a_method_call() {
    // Same JLS §14.11.1 requirement as the sibling test above, but for the
    // shape whose return type the receiver's member lookup resolves: the
    // scrutinee is a call to a method declared on a *different file's*
    // class, whose return type is a bare,
    // unqualified reference to an enum nested inside that same declaring
    // class (`Keyword getKeyword()` inside `Modifier`, referring to
    // `Modifier.Keyword` without qualification). Resolving `Keyword` here
    // requires the owner-aware resolver's `resolve_nested_type` fallback —
    // the plain, owner-blind resolver reads it as `Error`, so the switch's
    // scrutinee type is never `Modifier.Keyword` and the enum-constant guard
    // in `infer_pat` never fires.
    let mut db = TestDb::new();
    db.add_java(
        "class Modifier { enum Keyword { PUBLIC, PRIVATE } Keyword getKeyword() { return Keyword.PUBLIC; } }",
    );
    let (sf, _) = db.add_java(
        "class T { void f(Modifier m) { switch (m.getKeyword()) { case PUBLIC: break; case PRIVATE: break; } } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics(db.db(), sf);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedName),
        "a switch case naming a bare-returned nested enum constant across files must not emit J06004, got {diags:?}"
    );
}

#[test]
fn java_bare_return_in_value_method_emits_missing_return_value() {
    let (mut db, sf) = TestDb::single_java("class T { int f() { return; } }");
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::MissingReturnValue),
        "`return;` in an int method must emit J20004"
    );
}

#[test]
fn java_value_return_in_void_method_emits_unexpected_return_value() {
    let (mut db, sf) = TestDb::single_java("class T { void f() { return 1; } }");
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnexpectedReturnValue),
        "`return 1;` in a void method must emit J20005"
    );
}

#[test]
fn java_correct_returns_are_silent() {
    let (mut db, sf) =
        TestDb::single_java("class T { int f() { return 1; } void g() { return; } }");
    db.seal_workspace();
    let f = infer_diagnostics_at(db.db(), sf, 0, 0);
    let g = infer_diagnostics_at(db.db(), sf, 0, 1);
    let bad = |ks: &[vlie_diagnostics::DiagnosticKind]| {
        ks.contains(&vlie_diagnostics::DiagnosticKind::MissingReturnValue)
            || ks.contains(&vlie_diagnostics::DiagnosticKind::UnexpectedReturnValue)
    };
    assert!(!bad(&f) && !bad(&g), "well-formed returns must be silent");
}

#[test]
fn java_return_in_void_lambda_not_checked_against_method() {
    // The lambda's `return;` returns from the lambda, not the `int` method, so
    // no MissingReturnValue for the method.
    let (mut db, sf) = TestDb::single_java(
        "interface R { void run(); } class T { int f() { R r = () -> { return; }; return 1; } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::MissingReturnValue),
        "a return inside a lambda must not be checked against the enclosing method"
    );
}

#[test]
fn java_new_interface_emits_abstract_type_instantiation() {
    let (mut db, sf) =
        TestDb::single_java("interface I {} class T { void f() { Object a = new I(); } }");
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::AbstractTypeInstantiation),
        "`new I()` on an interface must emit J14008"
    );
}

#[test]
fn java_new_concrete_class_is_silent() {
    let (mut db, sf) =
        TestDb::single_java("class C {} class T { void f() { Object a = new C(); } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::AbstractTypeInstantiation),
        "`new C()` on a concrete class must not emit J14008"
    );
}

#[test]
fn java_generic_call_violating_bound_emits_inferred_type_violates_bounds() {
    // `keep` requires `U extends Animal`; `Rock` is unrelated, so inferring
    // `U = Rock` violates the bound (J10003). `f` is member 1 of class `T`
    // (top-level item 2, after `Animal` and `Rock`).
    let (mut db, sf) = TestDb::single_java(
        "class Animal {} class Rock {} class T { <U extends Animal> void keep(U u) {} void f(Rock r) { keep(r); } }",
    );
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 2, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "inferring U = Rock against `U extends Animal` must emit J10003"
    );
}

#[test]
fn java_generic_call_conforming_bound_is_silent() {
    // `Dog extends Animal`, so inferring `U = Dog` conforms — no J10003.
    let (mut db, sf) = TestDb::single_java(
        "class Animal {} class Dog extends Animal {} class T { <U extends Animal> void keep(U u) {} void f(Dog d) { keep(d); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "inferring U = Dog against `U extends Animal` must not emit J10003"
    );
}

#[test]
fn java_generic_call_conforming_intersection_bound_is_silent() {
    // `CID` implements both `Modish` and `Tokish`, so inferring `T = CID`
    // against `T extends Modish & Tokish` conforms — no J10003. Regression for
    // the intersection-bound `TypeRef` resolving with a hardcoded `NotNull`
    // nullability: an ordinary unannotated Java argument's inferred type
    // carries `Unknown`, and comparing `Unknown` against a `NotNull` bound
    // failed nullability compatibility before the bound's members were ever
    // checked, even though `CID` genuinely implements both. `f` is member 1 of
    // class `T` (top-level item 3, after `Modish`, `Tokish`, and `CID`).
    let (mut db, sf) = TestDb::single_java(
        "interface Modish {} interface Tokish {} class CID implements Modish, Tokish {} class T { <U extends Modish & Tokish> void validate(U u) {} void f(CID c) { validate(c); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "inferring U = CID against `U extends Modish & Tokish` must not emit J10003"
    );
}

#[test]
fn java_external_call_with_class_level_bound_substitutes_receiver_type_argument() {
    // `MappingIterator<T>`-shaped repro, with both of its real sibling
    // overloads, since a single overload is applicable whatever the bound
    // reads and so takes both to exercise the substitution. It stands as
    // the direct, positive spec of the fixed behavior. `HashSet` isn't a
    // `List`, so `List`'s overload must be inapplicable, leaving only the
    // `Collection`-bounded one; that overload's own bound is written in
    // terms of the *class's* type parameter `T`, not a method-level one, and
    // must substitute `T` with the receiver's actual `Bean` before checking
    // `HashSet<Bean>` against it — trivially satisfied (`Bean` is a
    // supertype of itself). Left unsubstituted, both this applicability
    // check *and* the final bound check compared against the class's raw,
    // unrelated `T` instead, reporting a bound violation on every such
    // external call regardless of what the receiver actually supplied
    // (issue #327). `f` is member 0 of `Repro` (top-level item 5, after
    // `Collection`, `List`, `ArrayList`, `HashSet` and `Iter`).
    let (mut db, sf) = TestDb::single_java(
        "interface Collection<E> {} \
         interface List<E> extends Collection<E> {} \
         class ArrayList<E> implements List<E> {} \
         class HashSet<E> implements Collection<E> {} \
         class Bean {} \
         class Iter<T> { \
             <L extends List<? super T>> L readAll(L resultList) { return resultList; } \
             <C extends Collection<? super T>> C readAll(C results) { return results; } \
         } \
         class Repro { void f(Iter<Bean> it) { it.readAll(new HashSet<Bean>()); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 5, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "HashSet<Bean> must resolve to the Collection-bounded overload and \
         conform to Collection<? super Bean> once T is substituted from the \
         receiver, not the class's raw T"
    );
}

#[test]
fn java_self_call_with_class_level_bound_disambiguates_generic_sibling_overloads() {
    // Two overloads of the same arity, each generic over the *class's* own
    // type parameter `T` in a different way (`L extends List<? super T>` vs.
    // `C extends Collection<? super T>`): `List` is more specific than
    // `Collection` (JLS §15.12.2.5), so `readAll(new ArrayList<T>())` from
    // within the class must resolve unambiguously to the `List`-bounded
    // overload. Left unsubstituted, both bounds keyed as the same raw,
    // unrelated `T`, and `more_specific`'s own bound check could never tell
    // them apart, reporting J11006 on every such self-call regardless (issue
    // #327). `readAll()` is member 2 of `Iter` (top-level item 3, after
    // `Collection`, `List` and `ArrayList`).
    let (mut db, sf) = TestDb::single_java(
        "interface Collection<E> {} \
         interface List<E> extends Collection<E> {} \
         class ArrayList<E> implements List<E> {} \
         class Iter<T> { \
             <L extends List<? super T>> L readAll(L resultList) { return resultList; } \
             <C extends Collection<? super T>> C readAll(C results) { return results; } \
             List<T> readAll() { return readAll(new ArrayList<T>()); } \
         }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "readAll(new ArrayList<T>()) must resolve to the more-specific \
         List-bounded overload, not report an ambiguity"
    );
}

#[test]
fn java_bitwise_and_on_integral_operand_widens_instead_of_boolean() {
    // Java's single-char `&` on integral operands is bitwise-AND, typed as
    // the promoted numeric type (JLS 15.22.1) — not the always-`boolean`
    // result of `&&`/boolean `&`. The HIR used to lower `&` and `&&` to the
    // same `BinaryOp::And`, so a byte-typed `&` was mistyped as `boolean`, and
    // `int x = b & 0xF` spuriously reported J08001 (the `hudson/Util.java`
    // `toDigit(b & 0xF)` shape from issue #327); `&` now lowers to
    // `BinaryOp::BitAnd`, which carries the operand-dependent rule.
    let (mut db, sf) = TestDb::single_java("class T { void f(byte b) { int x = b & 0xF; } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics(db.db(), sf).contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "byte & int-literal must widen to an integral type assignable to `int`, not `boolean`"
    );
}

#[test]
fn java_bitwise_and_argument_widens_instead_of_boolean() {
    // Same bug, argument-position manifestation (J11003 instead of J08001):
    // passing a byte-typed `&` expression to an `int` parameter used to be
    // rejected because the argument was mistyped `boolean`.
    let (mut db, sf) = TestDb::single_java(
        "class T { static void toDigit(int x) {} void f(byte b) { toDigit(b & 0xF); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch),
        "byte & int-literal must be assignable to an `int` parameter, not typed `boolean`"
    );
}

#[test]
fn java_logical_and_still_types_as_boolean() {
    // Regression guard: `&&`/`||` (and boolean `&`/`|`) must keep typing as
    // `boolean` — only integral operands should take the widened-numeric
    // path added for bitwise `&`/`|`.
    let (mut db, sf) =
        TestDb::single_java("class T { void f(boolean a, boolean b) { boolean x = a && b; } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics(db.db(), sf).contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "boolean && boolean must still type as boolean"
    );
}

#[test]
fn java_overload_prefers_concrete_over_bound_violating_generic() {
    // `add`'s generic overload requires `A extends Sitter`; `Toy` isn't a
    // `Sitter`, so it is not applicable and the concrete `add(Toy)` overload
    // must be selected instead — no J10003 for a candidate the call was
    // never actually resolved to. Regression for a real javaparser corpus
    // false positive: an `overload-cand` synthetic owner made the generic
    // candidate's bound check vacuously pass during applicability, so it
    // could win over the concrete overload and then report its own
    // (spurious) bound violation.
    let (mut db, sf) = TestDb::single_java(
        "class Sitter {} class Toy extends Sitter {} class Rock {} \
         class T { <A extends Sitter> A add(A a) { return a; } Rock add(Rock r) { return r; } \
         void f(Rock r) { add(r); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "`add(r)` must resolve to `add(Rock)`, not the bound-violating generic overload"
    );
}

#[test]
fn java_wildcard_bounded_type_param_solves_from_expected_context_not_the_arguments_wider_type() {
    // vavr's `CheckedFunction1.narrow` shape: `static <T1, R> Fn<T1, R>
    // narrow(Fn<? super T1, ? extends R> f)` called as `Fn<Integer,
    // CharSequence> narrowFunction = narrow(wideFunction)` where
    // `wideFunction: Fn<Number, MyString>`. Matching the *argument*'s
    // concrete `Number`/`MyString` against the wildcard-bounded parameter
    // used to record an exact binding (`T1 = Number`, `R = MyString`) as if
    // the wildcard weren't there — but `? super T1` only establishes an
    // *upper* bound (`T1 <: Number`) and `? extends R` only a *lower* bound
    // (`R >: MyString`), not an equality. LUB-ing that spurious exact
    // binding against the genuinely exact one the expected context supplies
    // (`T1 = Integer`, `R = CharSequence`, from `narrow`'s own `Fn<T1, R>`
    // return type matched against the declared local) picked the *wider* of
    // the two — `Number`, not `Integer` — reporting the correctly-typed
    // call itself as a mismatch.
    let (mut db, sf) = TestDb::single_java(
        "class Num {} class Int extends Num {} \
         interface Seq {} class Str implements Seq {} \
         interface Fn<A, B> {} \
         class Holder { static <T1, R> Fn<T1, R> narrow(Fn<? super T1, ? extends R> f) { return null; } } \
         class T { void g(Fn<Num, Str> wideFunction) { \
         Fn<Int, Seq> narrowFunction = Holder.narrow(wideFunction); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 6, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "narrow(wideFunction) must solve T1 = Int, R = Seq from the expected context, not Num/Str from the argument"
    );
}

#[test]
fn java_bounded_type_param_argument_applies_to_a_sibling_overloads_matching_concrete_bound() {
    // vavr's `Maps.put` shape: `static <K, V, M extends Box<K, V>> M put(M
    // map, Pair<K, V> entry, Object merge) { return put(map, entry); }`
    // recursing into the 2-arg sibling `put(M map, Pair<K, V> entry)`.
    // The argument side of the call, the recursive call's own `map: M`, is
    // a type variable bounded by `Box<K, V>` through its declaration, so it
    // meets the 2-arg sibling's `M extends Box<K, V>` and that overload
    // applies.
    let (mut db, sf) = TestDb::single_java(
        "class Pair<A, B> {} class Box<K, V> {} \
         class T { \
         static <K, V, M extends Box<K, V>> M put(M map, Pair<K, V> entry) { return map; } \
         static <K, V, M extends Box<K, V>> M put(M map, Pair<K, V> entry, Object merge) { \
         return put(map, entry); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "put(map, entry) must resolve to the 2-arg sibling using map's own bound"
    );
}

#[test]
fn java_f_bounded_type_param_solved_to_a_sibling_methods_own_f_bounded_type_param_is_not_a_bound_violation()
 {
    // vavr's `TreeMultimap`/`Maps` builder shape: `<K extends Comparable<K>>
    // mapOf(K key)` calls into `Builder.<K extends Comparable<K>> of(K key)`,
    // binding `of`'s own `K` to `mapOf`'s own `K` — a type parameter solving
    // to *another method's* type parameter, both self-bounded the same way.
    // `SubtypeChecker::is_subtype` can never verify this on its own: the
    // solved `K` is a bare `TypeParam` whose owner is `resolve_generic_
    // method`'s synthetic (`DeclOrigin::Error`) per-call placeholder, which
    // carries no real declaration for `vlie_declaration_index::type_decl` to read bounds
    // from — so the check read as an unverifiable (and therefore reported)
    // bound violation on every such F-bounded generic-to-generic call.
    let (mut db, sf) = TestDb::single_java(
        "interface Comparable<T> {} class Box<K> {} \
         class Builder { static <K extends Comparable<K>> Box<K> of(K key) { return null; } } \
         class T { static <K extends Comparable<K>> Box<K> mapOf(K key) { return Builder.of(key); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "Builder.of(key) must not report a bound violation for K solved to mapOf's own K"
    );
}

#[test]
fn java_unbounded_type_param_argument_applies_to_an_unbounded_type_param_sibling_parameter() {
    // vavr's `HashMap.of(K k1, V v1, K k2, V v2)` calling its own sibling
    // `of(K k1, V v1)` with its own K/V: an *unbounded* type-parameter
    // argument (no `extends` clause to try) against an *unbounded*
    // type-parameter target of a different method. `check_type_param_
    // against` only ever proves `sub <: sup` through `sub`'s own declared
    // bounds, and an unbounded parameter has none — so this direction
    // always failed, even though an unconstrained argument is exactly as
    // good a fit for an unconstrained target as anything else (the mirror
    // rule already accepts "almost anything" there). The mirror direction
    // was unreachable whenever `sub` was itself a type parameter, since
    // Rust's match dispatch picked the (failing) forward-only arm first.
    let (mut db, sf) = TestDb::single_java(
        "class Box<K, V> {} \
         class T { static <K, V> Box<K, V> of(K k1, V v1) { return null; } \
         static <K, V> Box<K, V> of(K k1, V v1, K k2, V v2) { return of(k1, v1); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "of(k1, v1) must resolve to the sibling of(K, V) overload using its own unbounded K/V"
    );
}

#[test]
fn java_overload_prefers_concrete_param_over_unbounded_generic_when_both_applicable() {
    // JLS §15.12.2.5: with two applicable, same-arity candidates — the
    // unbounded generic `<X> X assertThat(X)` (param defaults to `Object`)
    // and the concrete `assertThat(Narrow)` — the concrete overload is more
    // specific (its param is a subtype of the generic's `Object`-bounded
    // param) and must win, declaration order notwithstanding. Before the
    // fix, `more_specific`'s subtype comparison was inverted — it
    // compared the *other* candidate's params against this one's instead of
    // the reverse — so the broader generic overload was kept as `best`, its
    // return type substituted to `Narrow`, and the following `.isTrue()`
    // call on that `Narrow` (which has no such method) spuriously failed to
    // resolve (J06005) instead of resolving through `Bool`.
    let (mut db, sf) = TestDb::single_java(
        "class Wide {} class Narrow extends Wide {} class Bool { void isTrue() {} } \
         class T { static <X> X assertThat(X actual) { return actual; } \
         static Bool assertThat(Narrow actual) { return new Bool(); } \
         void f(Narrow n) { assertThat(n).isTrue(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "assertThat(n) must resolve to the concrete assertThat(Narrow) overload, not the generic one"
    );
}

#[test]
fn java_constructor_method_reference_matches_zero_arg_sam_target() {
    // `Type::new` (a constructor reference) lowers `Expr::MethodRef` with the
    // sentinel `method_name` `"new"` (there is no real member literally
    // named `new` to look up — `new` is a keyword). Before the fix, method
    // reference resolution only ever searched a type's *methods*, never its
    // constructors, for both source- and bytecode-origin owners — so
    // `Box::new` assigned to a `Maker<Box>` (SAM arity 0) never found a
    // matching candidate and fell back to typing the whole reference as
    // plain `Object`, producing a spurious J08001 `TypeMismatch` against the
    // declared `Maker<Box>` target instead of resolving through the SAM.
    let (mut db, sf) = TestDb::single_java(
        "interface Maker<T> { T make(); } class Box { Box() {} void poke() {} } \
         class T { void f() { Maker<Box> m = Box::new; m.make().poke(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "Box::new must resolve through the Maker<Box> SAM target, not fall back to Object"
    );
}

#[test]
fn java_overload_prefers_narrower_primitive_widening_over_wider_one() {
    // JLS §15.12.2.5: among same-arity primitive overloads, the one whose
    // params require a *narrower* widening conversion from the actual
    // argument types is more specific — `f(int, int)` beats `f(long, long)`
    // when called with `int` arguments, unambiguously. Before the fix,
    // `more_specific` used pure reference-subtyping (`is_subtype`), which
    // never holds between two distinct primitive types (`int` is not a
    // *subtype* of `long` — only widening-convertible to it) — so neither
    // candidate ever dominated the other and the call was spuriously
    // reported ambiguous (J11006).
    let (mut db, sf) = TestDb::single_java(
        "class T { static void f(int a, int b) {} static void f(long a, long b) {} \
         void g(int x) { f(x, x); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "f(int, int) must unambiguously win over f(long, long) for int arguments"
    );
}

#[test]
fn java_vararg_overload_selects_by_literal_arguments_own_natural_type() {
    // vavr's `AbstractTraversableTest.ofAll` shape: eight sibling
    // primitive-vararg overloads (`ofAll(boolean...)`, `ofAll(byte...)`,
    // … `ofAll(double...)`, …), called with double-literal arguments
    // (`ofAll(1d, 2d, 3d)`). `select_best_candidate`'s own arg-type
    // closures mapped every non-`Resolved` `InferTy` — including a
    // literal's `IntLiteral`/`FloatLiteral` — to `Error`, not just a
    // genuinely unresolved `Var`. `Error`'s unconditional applicability
    // then made *every* primitive-vararg sibling strict-applicable at
    // once regardless of the literal's real type, and `most_specific`
    // (unable to rank unrelated primitives against each other) kept
    // whichever sibling was declared first — so every such overload set
    // silently picked its first-declared candidate, never the one the
    // arguments actually named.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} \
         class T { static A f(boolean... e) { return null; } \
         static B f(double... e) { return null; } \
         void g() { B b = f(1d, 2d, 3d); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "f(1d, 2d, 3d) must resolve to f(double...), not the first-declared f(boolean...)"
    );
}

#[test]
fn java_overload_prefers_boxed_wrapper_over_generic_when_argument_needs_boxing() {
    // AssertJ-shaped overload set (vavr's `AbstractValueTest`): a generic
    // `<T> ObjectAssert<T> assertThat(T actual)` alongside a concrete
    // `BooleanAssert assertThat(Boolean actual)`. Calling `assertThat(b)`
    // with a primitive `boolean` argument needs boxing either way, so both
    // candidates are only loose-phase (not strict-phase) applicable — but
    // `Boolean` is still a genuine reference subtype of `Object` (`T`'s
    // bound), so `assertThat(Boolean)` must be the unique most-specific
    // winner, not an ambiguous tie.
    let (mut db, sf) = TestDb::single_java(
        "class Boolean {} class BooleanAssert {} class ObjectAssert<T> {} \
         class T { protected <X> ObjectAssert<X> assertThat(X actual) { return null; } \
         protected BooleanAssert assertThat(Boolean actual) { return null; } \
         void f(boolean b) { assertThat(b); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "assertThat(b) must resolve to assertThat(Boolean), not report ambiguity with assertThat(T)"
    );
}

#[test]
fn java_unbound_instance_method_reference_prepends_the_receiver_to_its_own_arity() {
    // `Type::instanceMethod` (an unbound reference — `Pair::_2` here) parses
    // identically to `instance::method` at the syntax level (Java can't
    // tell type-qualified from instance-qualified without semantic
    // resolution), so its own concrete arity must count the *receiver* as
    // an implicit leading parameter, exactly like an unbound reference does
    // at any real call site (`Pair::_2` used where a `Function<Pair, ?>` is
    // expected calls `p -> p._2()`, a 1-param shape).
    //
    // Before the fix, every `Type::instanceMethod` reference read as
    // *bound* (no receiver prepended), so its own natural arity was one
    // short of its real SAM shape — `Pair::_2` (really 1-param) read as
    // 0-param, which then matched *any* single-abstract-method interface
    // regardless of its own arity, making an unrelated same-name overload
    // with a genuinely different SAM arity (`map(TwoArg)`) look
    // simultaneously applicable — spuriously ambiguous (J11006).
    let (mut db, sf) = TestDb::single_java(
        "class Pair { Object _2() { return null; } } \
         interface OneArg { Object apply(Pair p); } \
         interface TwoArg { Object apply(Pair a, Pair b); } \
         class T { Object map(OneArg f) { return null; } \
         Object map(TwoArg f) { return null; } \
         void g() { map(Pair::_2); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "map(Pair::_2) must resolve to map(OneArg) unambiguously (1-param `Pair::_2` applies to \
         OneArg's 1-param SAM, not TwoArg's 2-param one), got {diags:?}"
    );
}

#[test]
fn java_generic_overload_prefers_fixed_arity_over_vararg_sibling() {
    // JLS §15.12.2: a fixed-arity candidate is always preferred over a
    // vararg sibling within the same applicability phase — a vararg method
    // only ever competes once no fixed-arity candidate applies at all.
    // AssertJ/vavr's `AbstractValueTest` declares exactly this shape,
    // `<X> A of(X element)` alongside a vararg sibling. Before the fix,
    // `most_specific`'s comparison between the fixed-arity candidate's bare
    // `X` and the vararg candidate's array-typed param was vacuously true in
    // the vararg's favor (an unbound type param's empty bound set mirrors
    // any type, including an array), so `of(1)` always picked the vararg
    // overload over its fixed-arity sibling — here surfaced by its
    // unrelated `B` return type mismatching the declared `A` local.
    let (mut db, sf) = TestDb::single_java(
        "class A {} class B {} class C {} \
         class T { <X> A of(X element) { return null; } \
         B of(C... elements) { return null; } \
         void f() { A a = of(1); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "of(1) must resolve to the fixed-arity of(X element), not the vararg sibling"
    );
}

#[test]
fn java_field_access_is_not_ambiguous_with_an_inherited_differently_shaped_method() {
    // JLS §6.5.6.1: a bare identifier read always resolves to a field when
    // one is visible — a field shadows a same-named method for simple-name
    // value resolution, so a method reached alongside a field of the same
    // name (e.g. a superclass's `map(Function)` next to a subclass's own
    // `map` field, vavr's `LinkedHashMap`-shaped pattern) is never a real
    // ambiguity. Before the fix, J06003's ambiguity check counted *any*
    // `Namespace::Value` candidate with a distinct owner, method or field
    // alike, so this ordinary field read was misreported as ambiguous.
    let (mut db, sf) = TestDb::single_java(
        "class Traversable { Object map(Object f) { return null; } } \
         class LinkedHashMap extends Traversable { \
         private final Object map = null; \
         boolean f() { return map == null; } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::AmbiguousReference),
        "reading the `map` field must not be reported ambiguous against the inherited map(Function) method"
    );
}

#[test]
fn java_bare_nested_type_reference_resolves_inside_a_generic_method_of_the_same_class() {
    // JLS §6.5.5/§6.4.1: a nested type of the enclosing class is visible
    // bare (unqualified) from anywhere inside that class, including from a
    // method that is itself generic (vavr's `Maps.OfEntries`, referenced
    // bare inside `Maps.distinctBy`'s own parameter list). Before the fix,
    // the method-type-param-aware resolver only carried the enclosing
    // class's `TypeId` through for nested-type lookup when that class *also*
    // declared its own class-level type parameters — `Maps` itself is a
    // plain (non-generic) utility class, so the owner never reached the
    // nested-type check at all, and the bare `OfEntries<K, V, M>` parameter
    // type silently resolved to `Error`, corrupting the local's type and
    // reporting every member access on it (`ofEntries.apply(...)`) as
    // unresolved.
    let (mut db, sf) = TestDb::single_java(
        "class Maps { \
         interface Fn<A, B> { B apply(A a); } \
         interface OfEntries<K, V, M> extends Fn<Object, M> {} \
         static <K, V, M> M distinctBy(M map, OfEntries<K, V, M> ofEntries) { \
         return ofEntries.apply(map); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "ofEntries.apply(map) must resolve: OfEntries<K,V,M> must not silently resolve to Error"
    );
}

#[test]
fn java_generic_static_method_return_type_resolves_its_own_nested_type_reference() {
    // Same root cause as the previous test, but through `resolve_generic_method`
    // (a *call-site* generic-method resolution, not the callee's own param
    // setup): a static factory method's return type can itself name a
    // nested type of the enclosing class (vavr's `HashMultimap`-shaped
    // `static <V> Builder<V> withSeq()`, `Builder` nested inside
    // `HashMultimap<K, V>`). Before the fix, the class-level type-param
    // placeholder `resolve_generic_method` builds for later substitution
    // was a synthetic (`DeclOrigin::Error`) `TypeId`, not the real
    // enclosing class — `resolve_type_ref_with_type_params`'s nested-type
    // lookup needs a real `DeclProvider`-backed id to find anything, so
    // `Builder` silently resolved to `Error` and every member access on
    // `withSeq()`'s result read as unresolved.
    let (mut db, sf) = TestDb::single_java(
        "class Container<K, V> { \
         static class Builder<V> { void put(V v) {} } \
         static <V> Builder<V> withSeq() { return null; } } \
         class T { void f() { Container.withSeq().put(null); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "Container.withSeq().put(null) must resolve: Builder<V> must not silently resolve to Error"
    );
}

#[test]
fn java_local_var_declared_type_resolves_enclosing_method_type_params_nested_in_type_args() {
    // vavr's `HashSet.unzip` shape: a local variable's declared type nests
    // the *enclosing method's own* type parameters inside another generic
    // type's arguments (`Tuple2<Box<T1>, Box<T2>>`, not a bare `T1`).
    // `resolve_type_ref_in_body_scope`'s method-type-param path only ever
    // resolved a bare top-level name and bailed to `Error` the moment the
    // type ref had any type arguments at all — so `T1`/`T2` here resolved to
    // `Error` regardless of the (correctly inferred) initializer, permanently
    // mismatching the local's declared type against it.
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {} class Tuple2<A, B> {} \
         class T { <T1, T2> void f(Tuple2<Box<T1>, Box<T2>> p) { \
         Tuple2<Box<T1>, Box<T2>> t = p; } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "the local's declared type must resolve T1/T2 against f's own type params, not Error"
    );
}

#[test]
fn java_lambda_argument_prefers_functional_interface_overload_over_bare_type_param_sibling() {
    // vavr's `Value.toLeft(R right)` / `toLeft(Supplier<? extends R> right)`
    // pair: a lambda argument must select the functional-interface overload
    // (JLS: a lambda expression is only compatible with a functional-
    // interface target type, never a plain type variable) — but an
    // unconstrained bare `R` vacuously "accepts" the lambda's own
    // `TypeKind::Function` value too, so if that candidate stays applicable
    // it wins the same way an unconstrained type param always wins against
    // a more specific sibling, binding `R` to the lambda's whole closure
    // type instead of its return type.
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {} interface Sup<T> { T get(); } \
         class T { <R> Box<R> f(R r) { return null; } \
         <R> Box<R> f(Sup<? extends R> s) { return null; } \
         void g() { Box<String> b = f(() -> \"x\"); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "f(() -> \"x\") must resolve to the Sup<? extends R> overload with R = String"
    );
}

#[test]
fn java_receiver_call_selects_functional_interface_overload_using_its_own_method_type_params() {
    // vavr's `Value.toLeft(R right)` / `toLeft(Supplier<? extends R> right)`
    // pair, called through an explicit receiver (`of(0).toLeft(() -> "x")`)
    // — a different, separate overload-disambiguation path
    // (the receiver's member lookup) from a bare/implicit-receiver call.
    // That scan resolved each candidate's declared param types against only
    // the *class's* own type parameters, never the candidate's *own*
    // method-level ones — so `toLeft(R right)`'s bare `R` (a method type
    // param, not `Value`'s class param) matched neither, fell through
    // ordinary type-name resolution, and became `Type::Error`. `Error` is
    // unconditionally applicable, so this candidate always won strict-phase
    // disambiguation outright over its `Supplier<? extends R>` sibling,
    // binding `R` to the whole lambda closure instead of its return type.
    let (mut db, sf) = TestDb::single_java(
        "class Foo {} interface Sup<T> { T get(); } \
         class Holder<T> { \
         <R> R f(R r) { return null; } \
         <R> R f(Sup<? extends R> s) { return null; } } \
         class T { void g(Holder<Integer> h) { Foo b = h.f(() -> new Foo()); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "h.f(() -> new Foo()) must resolve to the Sup<? extends R> overload with R = Foo"
    );
}

#[test]
fn java_var_null_emits_cannot_infer_local_var_type() {
    let (mut db, sf) = TestDb::single_java("class A { void m() { var x = null; } }");
    db.seal_workspace();
    assert!(
        infer_diagnostics(db.db(), sf)
            .contains(&vlie_diagnostics::DiagnosticKind::CannotInferLocalVariableType),
        "Java `var x = null` must emit J10004"
    );
}

#[test]
fn kotlin_val_null_does_not_emit_cannot_infer_local_var_type() {
    // Kotlin infers `Nothing?` for `val x = null` — it is denotable, so J10004
    // (a Java-only diagnostic) must stay silent.
    let (mut db, sf) = TestDb::single_kotlin("fun m() { val x = null }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics(db.db(), sf)
            .contains(&vlie_diagnostics::DiagnosticKind::CannotInferLocalVariableType),
        "Kotlin `val x = null` must not emit J10004"
    );
}

#[test]
fn kotlin_unsafe_call_on_nullable_param_emits_once() {
    // The test database has no stdlib members. Declare the property in
    // source so the nullable receiver diagnostic has a resolved target.
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(s: Text?): Int { val safe = s?.length; val unsafe = s.length; return s!!.length }
         class Text { val length: Int = 1 }",
    );
    db.seal_workspace();
    let count = infer_diagnostics(db.db(), sf)
        .iter()
        .filter(|k| **k == vlie_diagnostics::DiagnosticKind::KUnsafeCall)
        .count();
    assert_eq!(
        count, 1,
        "a nullable receiver access must emit exactly one K12004"
    );
}

/// A type parameter hides no typealias that a class of its name declares: a
/// name before a dot denotes no type parameter.
#[test]
fn a_kotlin_type_parameter_hides_no_member_alias_of_a_class() {
    let source = "class Outer {
             typealias Maybe<T> = T?
             fun <PARAMETER, V : Text> f() {
                 class Local { val length: Int = 1 }
                 val a: Outer.Maybe<ARGUMENT> = null
                 val unsafe = a.length
             }
         }
         open class Text { val length: Int = 1 }";
    for parameter in ["T", "Outer"] {
        for argument in ["Text", "Local", "V"] {
            let source = source
                .replace("PARAMETER", parameter)
                .replace("ARGUMENT", argument);
            let (mut db, file) = TestDb::single_kotlin(&source);
            db.seal_workspace();
            let found = infer_diagnostics_at(db.db(), file, 0, 1);
            assert_eq!(
                found,
                [vlie_diagnostics::DiagnosticKind::KUnsafeCall],
                "{parameter} {argument}"
            );
        }
    }
}

#[test]
fn kotlin_for_in_over_nullable_does_not_double_report_unsafe_call() {
    // `for (x in xs)` desugars to synthetic `xs.iterator()` / `.next()` calls, each
    // carrying the real `xs` receiver. Those synthetic (source-less) calls must not
    // be flagged, so no K12004 is produced (and certainly not one per synthetic call).
    let (mut db, sf) = TestDb::single_kotlin("fun f(xs: List<Int>?) { for (x in xs) {} }");
    db.seal_workspace();
    let count = infer_diagnostics(db.db(), sf)
        .iter()
        .filter(|k| **k == vlie_diagnostics::DiagnosticKind::KUnsafeCall)
        .count();
    assert_eq!(
        count, 0,
        "synthetic for-in desugar calls must not emit K12004"
    );
}

#[test]
fn java_var_typed_null_does_not_emit_cannot_infer_local_var_type() {
    // An explicit type means there is nothing to infer — no J10004.
    let (mut db, sf) = TestDb::single_java("class A { void m() { String x = null; } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics(db.db(), sf)
            .contains(&vlie_diagnostics::DiagnosticKind::CannotInferLocalVariableType),
        "Java `String x = null` must not emit J10004"
    );
}

/// The resolved nullability of the (single) `Expr::Cast` in the top-level
/// function's body, or `None` if there is no cast.
fn cast_result_nullability(
    db: &dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
) -> Option<Nullability> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let result = crate::infer_compat::inference(db, func);
    for (id, expr) in bwsm.body.exprs.iter() {
        if matches!(expr, vlie_hir_queries::Expr::Cast { .. })
            && let Some(t) = result.expr_types.get(id)
        {
            return Some(t.nullability(db));
        }
    }
    None
}

#[test]
fn safe_cast_yields_nullable_type() {
    let (mut db, sf) = TestDb::single_kotlin("fun f(x: Any): C? { return x as? C }\nclass C");
    db.seal_workspace();
    assert_eq!(
        cast_result_nullability(db.db(), sf),
        Some(Nullability::Nullable),
        "`x as? C` must have type `C?`"
    );
}

#[test]
fn unsafe_cast_yields_non_null_type() {
    let (mut db, sf) = TestDb::single_kotlin("fun f(x: Any): C { return x as C }\nclass C");
    db.seal_workspace();
    assert_eq!(
        cast_result_nullability(db.db(), sf),
        Some(Nullability::NotNull),
        "`x as C` must have type `C`"
    );
}

#[test]
fn java_cast_of_this_to_subclass_does_not_emit_inconvertible_cast() {
    // `this` inside `Executor` is statically `NotNull`, but the cast target
    // `OneOffExecutor` (like every cast target) carries `Unknown`
    // nullability. The two classes are directly related by `extends`, so
    // `(OneOffExecutor) this` must be legal per JLS 5.5 regardless of that
    // nullability mismatch — regression for the J08007 false positive where
    // `SubtypeChecker`'s nullability gate masked the real class hierarchy.
    let (mut db, sf) = TestDb::single_java(
        "class Executor { void f() { OneOffExecutor o = (OneOffExecutor) this; } } \
         class OneOffExecutor extends Executor {}",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::InconvertibleCast),
        "casting `this` down to a subclass must not emit J08007"
    );
}

#[test]
fn java_cast_between_unrelated_classes_still_emits_inconvertible_cast() {
    // Control for the fix above: two classes with no `extends`/`implements`
    // relationship must still be flagged, so nullability-erasure in
    // `check_inconvertible_cast` doesn't also erase the relatedness check.
    let (mut db, sf) =
        TestDb::single_java("class A {} class B {} class T { void f(A a) { B b = (B) a; } }");
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::InconvertibleCast),
        "casting between genuinely unrelated classes must still emit J08007"
    );
}

fn ctx_for<'db>(db: &'db dyn vlie_salsa::Db, sf: vlie_salsa::SourceFile) -> InferenceContext<'db> {
    ctx_for_member(db, sf, 0, 0)
}

/// Like [`ctx_for`], but targets the `member_index`-th method of the
/// `top_level`-th top-level item, for tests that need a context enclosed by a
/// specific class rather than always the file's first one.
fn ctx_for_member<'db>(
    db: &'db dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member_index: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member_index,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

// Regression: solving a generic type parameter against a `Primitive` argument
// (`5`) and an equal Kotlin builtin expected type (`Int` = `kotlin.Int`) must
// not widen to `Object` via LUB and mis-fire a mismatch. `val x: Int = id(5)`
// is valid for both a top-level and a member generic function.
#[test]
fn generic_call_to_matching_builtin_is_silent() {
    for (src, top_level, member) in [
        (
            "fun <T> id(x: T): T = x\nfun f() { val x: Int = id(5) }",
            1,
            0,
        ),
        (
            "class B { fun <T> id(x: T): T = x\nfun f() { val x: Int = id(5) } }",
            0,
            1,
        ),
    ] {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin(src);
        db.seal_workspace();
        assert!(
            !infer_diagnostics_at(db.db(), sf, top_level, member)
                .contains(&vlie_diagnostics::DiagnosticKind::KTypeMismatch),
            "`val x: Int = id(5)` must not report a type mismatch: {src}"
        );
    }
}

// The genuine mismatch still fires: `val s: S = id(5)` — `id` returns the
// argument's type, incompatible with `S`.
#[test]
fn generic_call_genuine_mismatch_still_fires() {
    // `S` is declared here because this database has no standard library, so
    // `String` would name an unresolved class, and a mismatch against an
    // unresolved type is a cascade inference suppresses (REQ-2205).
    let (mut db, sf) =
        TestDb::single_kotlin("class S\nfun <T> id(x: T): T = x\nfun f() { val s: S = id(5) }");
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::KTypeMismatch),
        "`val s: S = id(5)` must report a type mismatch"
    );
}

#[test]
fn generic_top_level_call_infers_return_type() {
    // `fun <T> id(x: T): T` called `id(5)` must type as `Int`, not `Error`.
    let (mut db, sf) = TestDb::single_kotlin("fun <T> id(x: T): T = x\nfun f() { id(5) }");
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id));
    assert!(
        call_ty.is_some_and(
            |t| crate::infer_compat::kotlin_view::primitive_of(db.db(), t)
                == Some(vlie_type_model::PrimitiveType::Int)
        ),
        "id(5) must infer Int, got {:?}",
        call_ty.map(|t| t.kind(db.db()))
    );
}

#[test]
fn kotlin_ambiguous_context_argument_emits_diagnostic() {
    // `f` declares two `context(...)` parameters of the same type; `log()`'s
    // single required context parameter matches both — K06017.
    let (mut db, sf) = TestDb::single_kotlin(
        "class Logger\ncontext(logger: Logger) fun log() {}\ncontext(a: Logger, b: Logger) fun f() { log() }",
    );
    db.seal_workspace();
    assert!(
        infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::KAmbiguousContextArgument),
        "two enclosing context receivers of the matching type must emit K06017"
    );
}

#[test]
fn kotlin_single_matching_context_argument_is_silent() {
    // Exactly one enclosing context parameter matches — resolves cleanly, no K06017.
    let (mut db, sf) = TestDb::single_kotlin(
        "class Logger\ncontext(logger: Logger) fun log() {}\ncontext(a: Logger) fun f() { log() }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::KAmbiguousContextArgument),
        "exactly one enclosing context receiver must resolve cleanly"
    );
}

#[test]
fn kotlin_call_without_context_params_is_unaffected() {
    // Regression guard: an ordinary call with no context(...) clause anywhere
    // must never emit K06017.
    let (mut db, sf) = TestDb::single_kotlin("fun log() {}\nfun f() { log() }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 1, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::KAmbiguousContextArgument),
        "an ordinary call with no context parameters must never emit K06017"
    );
}

/// A completed invocation may have been informed by its expected type alone.
#[test]
fn completed_builder_without_body_bounds_publishes_its_type_arguments() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { make {} }");
    db.seal_workspace();
    let mut ctx = ctx_for(db.db(), sf);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("make call");
    let ty = Type::new_unit(ctx.db);
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("test", &["make"]),
    );
    ctx.in_progress
        .method_type_args
        .insert(call, (owner, vec![ty]));
    let id = ctx.pcla.variable(call, 0);
    assert!(ctx.pcla.is_empty());
    assert_eq!(
        crate::infer_compat::walk::complete_body_variables(&ctx).get(&id),
        Some(&ty)
    );
}

/// A rejected speculative attribution undoes pending bounds and every
/// body-side effect, including a nested trial that committed to it.
#[test]
fn rejected_pcla_trial_restores_body_state() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { make {} }");
    db.seal_workspace();
    let mut ctx = ctx_for(db.db(), sf);
    let (call, lambda) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { args, .. } => Some((id, args[0])),
            _ => None,
        })
        .expect("make call");
    let vlie_hir_queries::Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda")
    };
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&body)
        .and_then(|&scope| ctx.bwsm.scopes.lambda_scopes(scope).next())
        .expect("lambda scope");
    let id = ctx.pcla.variable(call, 0);
    let new_id = ctx.pcla.variable(call, 1);
    let unit = Type::new_unit(ctx.db);
    let never = Type::new(ctx.db, TypeKind::Never, Nullability::NotNull);
    let variable = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let bound = Bound::lower(unit, BoundSource::Receiver);
    let check = crate::infer_compat::context::DeferredAssignability {
        expr: call,
        actual: unit,
        expected: unit,
        kind: crate::infer_compat::context::DeferredAssignabilityKind::Assignment,
    };
    ctx.pcla.record(ctx.db, id, bound, call);
    ctx.pcla.complete(&[(id, unit)]);
    crate::infer_compat::walk::pcla::defer_check(&mut ctx, id, check);
    crate::infer_compat::walk::pcla::bind_receiver(
        &mut ctx,
        scope,
        crate::infer_compat::context::LambdaReceiver { lambda, ty: unit },
    );
    ctx.pcla.begin_trial();
    ctx.pcla
        .commit_candidate(ctx.db, call, &[lambda], 2, &[(new_id, bound)]);
    ctx.pcla.complete(&[(id, never)]);
    assert_eq!(ctx.pcla.substitute_fixed(ctx.db, variable), never);
    crate::infer_compat::walk::pcla::consume(&mut ctx, lambda);
    assert!(crate::infer_compat::walk::pcla::take_checks(&mut ctx, id).is_some());
    ctx.pcla.begin_trial();
    crate::infer_compat::walk::pcla::bind_receiver(
        &mut ctx,
        scope,
        crate::infer_compat::context::LambdaReceiver { lambda, ty: never },
    );
    crate::infer_compat::walk::pcla::finish_trial(&mut ctx, true);
    crate::infer_compat::walk::pcla::finish_trial(&mut ctx, false);
    assert_eq!(ctx.pcla.bounds(id).count(), 1);
    assert_eq!(ctx.pcla.bounds(new_id).count(), 0);
    assert!(!ctx.pcla.committed(call));
    assert_eq!(
        crate::infer_compat::walk::complete_body_variables(&ctx).get(&id),
        Some(&unit)
    );
    assert_eq!(ctx.pcla.substitute_fixed(ctx.db, variable), unit);
    assert_eq!(ctx.postponed_assignability.get(&id).map(Vec::len), Some(1));
    assert!(!ctx.postponed_consumed_args.contains(&lambda));
    assert_eq!(
        ctx.lambda_receiver_scopes
            .get(&scope)
            .map(|receiver| receiver.ty),
        Some(unit)
    );
}

/// A joined body's bounds must retain the enclosing argument attribution,
/// and a compound error type supplies no constraint.
#[test]
fn joined_builder_bounds_preserve_argument_source_and_ignore_error_types() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { make {} }");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);
    let mut session = crate::infer_compat::infer::InferenceSession::new(ctx.view);
    let local = session.new_var(InferVarFlavour::Invocation);
    let external = InferVarId::new(0);
    let compound_error = Type::new(
        ctx.db,
        TypeKind::Array(Type::new_error(ctx.db)),
        Nullability::NotNull,
    );
    let concrete = Type::new_unit(ctx.db);
    crate::infer_compat::walk::pcla::import_bounds(
        &ctx,
        &mut session,
        &[local],
        &[
            (
                external,
                Bound::lower(compound_error, BoundSource::Receiver),
            ),
            (external, Bound::lower(concrete, BoundSource::Receiver)),
        ],
        Some(BoundSource::Argument(2)),
    );
    assert_eq!(
        session.queued_bounds_for(local).collect::<Vec<_>>(),
        vec![Bound::lower(concrete, BoundSource::Argument(2))]
    );
}

/// The Java check phase still determines the substituted return type of a
/// generic invocation whose lambda is an implicitly typed argument.
#[test]
fn java_generic_lambda_publishes_completed_return_type() {
    let (mut db, sf) = TestDb::single_java(
        "class Value { int length() { return 1; } }
         interface Maker<R> { R make(); }
         class Use {
             static <R> R make(Maker<R> maker) { return maker.make(); }
             void f() { var result = make(() -> new Value()); result.length(); }
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        1,
    );
    let body = vlie_hir_queries::function_body(db.db(), func);
    let inference = crate::infer_compat::inference(db.db(), func);
    assert!(
        inference.diagnostics.is_empty(),
        "{:?}",
        inference.diagnostics
    );
    let binding = body
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == "result").then_some(id))
        .expect("result binding");
    let ty = inference.binding_types.get(binding).expect("result type");
    let value_id = vlie_declaration_index::workspace_type_index(db.db()).lookup("", "Value")[0];
    assert!(
        matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == value_id),
        "{ty:?}"
    );
}

/// Nested builders should contribute bounds without reattributing the inner
/// builders exponentially many times as the nesting depth grows.
#[test]
fn nested_builder_incorporation_steps_grow_polynomially() {
    fn steps(depth: usize, related: bool) -> usize {
        let mut expression = "Value()".to_owned();
        for level in (0..depth).rev() {
            let link = if related && level > 0 {
                format!("put(captured{}); ", level - 1)
            } else {
                String::new()
            };
            let capture = if related && level + 1 < depth {
                format!("val captured{level} = get(); ")
            } else {
                String::new()
            };
            let independent = if related {
                "val independent = second(get(), Value()); independent.length(); "
            } else {
                ""
            };
            expression = format!("build {{ {link}{capture}{independent}put({expression}) }}");
        }
        let source = format!(
            "class Value {{ fun length(): Int = 1 }}\n\
             interface Sink<T> {{ fun put(value: T); fun get(): T }}\n\
             fun <T> build(block: Sink<T>.() -> Unit): T = TODO()\n\
             fun <A, B> second(a: A, b: B): B = b\n\
             fun f() {{ val result = {expression}; result.length() }}"
        );
        let (mut db, sf) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(4),
            0,
        );
        let body = vlie_hir_queries::function_body(db.db(), func);
        crate::infer_compat::infer::take_inference_steps();
        let inference = crate::infer_compat::inference(db.db(), func);
        let count = crate::infer_compat::infer::take_inference_steps();
        assert!(
            inference.diagnostics.is_empty(),
            "{source}: {:?}",
            inference.diagnostics
        );
        let binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, binding)| (binding.name.as_str() == "result").then_some(id))
            .expect("result binding");
        let ty = inference.binding_types.get(binding).expect("result type");
        let value_id = vlie_declaration_index::workspace_type_index(db.db()).lookup("", "Value")[0];
        assert!(
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == value_id),
            "{source}: {:?}; expected {:?}",
            ty.kind(db.db()),
            value_id
        );
        assert!(count > 0);
        count
    }
    for related in [false, true] {
        let small = steps(4, related);
        let large = steps(8, related);
        assert!(
            large <= 8 * small,
            "related: {related}, four builders: {small}, eight builders: {large}"
        );
    }
}

/// A concrete (non-`Postponed`, non-`Applied`) nominal type, e.g. standing in
/// for `String`, useful as a leaf binding value in the
/// `extract_postponed_bindings` tests below.
fn concrete_type<'db>(db: &'db dyn vlie_salsa::Db, simple_name: &str) -> Type<'db> {
    let tid = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("test", &[simple_name]),
    );
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn extract_postponed_bindings_direct_match_records_binding() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);

    let id = InferVarId::new(7);
    let param_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let arg_ty = concrete_type(db.db(), "String");

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert_eq!(
        out,
        vec![(id, Bound::lower(arg_ty, BoundSource::Receiver))],
        "a bare `Postponed` parameter type must record its argument as a binding"
    );
}

/// `S <: α?` binds `α` to what `S` is besides null. A variable that isn't
/// written nullable keeps the argument's null, as does Java's.
#[test]
fn extract_postponed_bindings_leaves_null_to_a_nullable_parameter() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);
    let id = InferVarId::new(7);
    let flavour = InferVarFlavour::BuilderReceiver;
    let string = concrete_type(db.db(), "String");
    let nullable_string = Type::new(db.db(), string.kind(db.db()).clone(), Nullability::Nullable);
    for (parameter, argument, bound) in [
        (Nullability::Nullable, nullable_string, string),
        (Nullability::Nullable, string, string),
        (Nullability::NotNull, nullable_string, nullable_string),
    ] {
        let param_ty = Type::new(db.db(), TypeKind::InferVar { id, flavour }, parameter);
        let mut out = Vec::new();
        extract_postponed_bindings(&ctx, param_ty, argument, &mut out);
        let bound = Bound::lower(bound, BoundSource::Receiver);
        assert_eq!(out, vec![(id, bound)], "{parameter:?} {argument:?}");
    }
}

/// The result of a lambda binds the variable of its expected result, but
/// for a lambda one of whose results is a call that the enclosing call
/// completes: that result joins the enclosing system with its variables.
#[test]
fn an_incomplete_lambda_result_binds_no_variable() {
    let source = "fun g() = 1\nfun f() { g() }";
    let (mut db, sf) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let mut ctx = ctx_for_member(db.db(), sf, 1, 0);
    let exprs = &ctx.bwsm.body.exprs;
    let result = exprs
        .iter()
        .find_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("the call of `g`");
    let lambda = ctx.bwsm.body.body_expr.expect("a body");
    let id = InferVarId::new(7);
    let flavour = InferVarFlavour::BuilderReceiver;
    let expected = Type::new(
        db.db(),
        TypeKind::InferVar { id, flavour },
        Nullability::NotNull,
    );
    let string = Type::new_unit(db.db());
    ctx.kotlin_joined_lambda_results
        .insert(lambda, vec![None, Some(result)]);

    let incomplete = crate::infer_compat::walk::NestedCall {
        call: result,
        owner: TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("test", &["g"]),
        ),
        declared_bounds: Vec::new(),
        pairs: Vec::new(),
        joined: Vec::new(),
        ret: string,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    };
    ctx.nested_calls.insert(result, incomplete);
    record_lambda_return_postponed_bindings::<vlie_inference_bodies::worklist_walk::WorklistWalk>(
        &mut ctx, lambda, expected, string,
    );
    assert!(ctx.pcla.is_empty());

    ctx.nested_calls.remove(&result);
    record_lambda_return_postponed_bindings::<vlie_inference_bodies::worklist_walk::WorklistWalk>(
        &mut ctx, lambda, expected, string,
    );
    let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
    assert!(
        matches!(bounds.as_slice(), [only] if only.ty == string),
        "{bounds:?}"
    );
}

#[test]
fn extract_postponed_bindings_preserves_nested_nullability() {
    for (language, (mut db, sf)) in [
        (
            vlie_core::Language::Kotlin,
            TestDb::single_kotlin("fun f() {}"),
        ),
        (
            vlie_core::Language::Java,
            TestDb::single_java("class Test { void f() {} }"),
        ),
    ] {
        db.seal_workspace();
        let ctx = ctx_for(db.db(), sf);
        let db = db.db();
        let id = InferVarId::new(7);
        let variable = Type::new(
            db,
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let element = concrete_type(db, "String").with_top_nullability(db, Nullability::Nullable);
        let non_null_box = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("test", &["Box"]),
                ),
                args: Box::new([TypeArg::Invariant(element)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_box = non_null_box.with_top_nullability(db, Nullability::Nullable);
        let nullable_bound = if language == vlie_core::Language::Kotlin {
            non_null_box
        } else {
            nullable_box
        };

        for (param, actual, expected) in [
            (variable, nullable_box, nullable_box),
            (
                variable.with_top_nullability(db, Nullability::Nullable),
                nullable_box,
                nullable_bound,
            ),
            (
                variable.with_top_nullability(db, Nullability::Nullable),
                non_null_box,
                non_null_box,
            ),
        ] {
            let mut out = Vec::new();
            extract_postponed_bindings(&ctx, param, actual, &mut out);
            let expected = Bound::lower(expected, BoundSource::Receiver);
            assert_eq!(out, vec![(id, expected)], "{language:?} bound reduction");
        }
    }
}

#[test]
fn extract_postponed_bindings_nested_applied_match_records_binding() {
    // `Box<Postponed>` vs `Box<String>` — same base, one level of `Applied`
    // nesting — must extract the binding from the type-argument position.
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);

    let id = InferVarId::new(3);
    let box_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["Box"]),
    );
    let postponed = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let param_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(postponed)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let concrete = concrete_type(db.db(), "String");
    let arg_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(concrete)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert_eq!(
        out,
        vec![(id, Bound::equal(concrete, BoundSource::Receiver))],
        "matching `Applied` bases must recurse into type-argument positions"
    );
}

#[test]
fn extract_postponed_bindings_mismatched_applied_base_records_nothing() {
    // Fix regression guard: `Box<Postponed>` (parameter) vs a *different*
    // `Applied` base (argument) must not zip the two type-argument lists
    // positionally — that pairing is only sound when both `Applied` types
    // share the same base `TypeId`. A mismatching base must contribute no
    // binding, not a guessed one.
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);

    let id = InferVarId::new(5);
    let box_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["Box"]),
    );
    let other_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["SpecialContainer"]),
    );
    let postponed = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let param_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(postponed)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let concrete = concrete_type(db.db(), "String");
    let arg_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: other_tid,
            args: Box::new([TypeArg::Invariant(concrete)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert!(
        out.is_empty(),
        "a differently-based `Applied` argument must not be zipped against the parameter's \
         type-argument list"
    );
}

#[test]
fn java_reassigned_captured_local_does_not_emit_kotlin_smartcast_diagnostic() {
    // K17005 (`KCapturedVariableSmartcastImpossible`) is a Kotlin-only stability
    // reason (kotlinc's `CAPTURED_VARIABLE`, which only applies to a local
    // `var`) — see project/specs/SPC-1680-kotlin-smart-cast-diagnostics.md.
    // A Java lambda reassigning an enclosing local structurally matches the
    // same "captured and mutated" shape `compute_captured_mutated_locals`
    // detects for Kotlin (a null-check narrowing on `x` is active, and `x` is
    // reassigned from inside a nested lambda), so without a language gate this
    // Kotlin-only code leaked into Java bodies too. `Box`/`Callback` are
    // locally defined (not `java.lang.Object`/`Runnable`) since the gold/test
    // harness has no JDK classpath and an unresolved receiver type would
    // short-circuit to `Error`, masking the narrowing this test depends on.
    let (mut db, sf) = TestDb::single_java(
        "class Box { int size; } \
         interface Callback { void call(); } \
         class T { int f(Box p) { \
             Box x = p; \
             Callback c = () -> { x = null; }; \
             if (x != null) { return x.size; } \
             return 0; \
         } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::KCapturedVariableSmartcastImpossible),
        "a Java local reassigned from a nested lambda must never emit the \
         Kotlin-only K17005 diagnostic"
    );
}

#[test]
fn settled_unstable_captured_local_clears_smart_cast_marker() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box\n\
         fun example(p: Box?) {\n\
             var value: Box? = p\n\
             val f = {\n\
                 val result = if (value != null) \"value: $value\" else \"none\"\n\
                 value = null\n\
                 result\n\
             }\n\
             f()\n\
         }\n",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let result = crate::infer_compat::inference(db.db(), func);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| d.kind
                == vlie_diagnostics::DiagnosticKind::KCapturedVariableSmartcastImpossible),
        "interpolating a captured nullable local must emit no K17005: {:?}",
        result.diagnostics
    );
    assert!(
        result.smart_casts().is_empty(),
        "an unstable captured local read must not retain an InferenceResult::smart_casts marker"
    );
}

#[test]
fn postponed_variable_identity_is_body_qualified_and_index_sensitive() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { g() }\nfun g() { f() }");
    db.seal_workspace();
    let mut ctx = ctx_for(db.db(), sf);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("parent call");
    let id = ctx.pcla.variable(call, 0);
    assert_eq!(id, ctx.pcla.variable(call, 0));
    assert_ne!(id, ctx.pcla.variable(call, 1));

    let child_func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let child_body = vlie_hir_queries::function_body(db.db(), child_func);
    let child_call = child_body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("child call");
    let child = ctx.pcla.fork_body(child_func, child_body.body.exprs.len());
    let child_id = child.variable(child_call, 0);
    assert_ne!(id, child_id);
    assert_eq!(child.local_call(child_id), Some(child_call));
    assert!(child.ancestor_variable(id));
    assert_eq!(ctx.pcla.local_call(id), Some(call));
}

#[test]
fn java_bare_call_to_inherited_generic_method_substitutes_via_extends_clause() {
    // `getGen()` is declared in `Base<G>`, called with an implicit `this`
    // from `Mid`, which binds `G` to `Holder<String>` via its own `extends`
    // clause. Before this fix, a bare (no-receiver) call to an *inherited*
    // member always resolved its return type using the declaring class's own
    // unbound type parameter, ignoring the subclass's actual binding — so
    // `.create()` on the result reported unresolved (J06005). Explicit-
    // receiver calls (`mid.getGen()`) already substituted correctly; only the
    // implicit-`this` path had the gap.
    let (mut db, sf) = TestDb::single_java(
        "interface Holder<T> { T create(); } \
         class Base<G> { G getGen() { return null; } } \
         class Mid extends Base<Holder<String>> { \
         void use() { getGen().create(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "getGen() must resolve to Holder<String> via Mid's own extends clause"
    );
}

#[test]
fn java_bare_call_to_inherited_generic_method_substitutes_through_a_generic_subclass() {
    // Same gap, but the subclass is itself generic (`Mid<C, E> extends
    // Base<Holder<C, E>>`) — the shape of guava-testlib's
    // `AbstractContainerTester<C, E> extends AbstractTester<G>`, whose own
    // `getSubjectGenerator().createTestSubject()`/`.create(array)` calls
    // produced a large share of guava's real-world J06005 false positives.
    let (mut db, sf) = TestDb::single_java(
        "interface Holder<T, E> { T create(); } \
         class Base<G> { G getGen() { return null; } } \
         class Mid<C, E> extends Base<Holder<C, E>> { \
         void use() { getGen().create(); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 2, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "getGen() must resolve to Holder<C, E> via Mid's own extends clause"
    );
}

#[test]
fn java_foreach_over_class_type_param_bounded_by_a_parameterized_iterable_substitutes_element_type()
{
    // `resolve_type_param_bound_types`'s class/interface-owner branch
    // resolved a type parameter's bound to a bare `TypeId` with an empty
    // argument list, dropping the bound's own type arguments (only a
    // method-level type parameter's bound kept them, via
    // `method_type_param_bound_types`). For a *class*-level type parameter
    // declared `T extends Iterable<? extends Elem>`, member lookup on a
    // `for (Elem e : target)` loop (`target: T`) found `Iterable`'s
    // `iterator()`/`next()` with nothing to substitute `Iterable<E>`'s own
    // `E` with, so the loop variable collapsed to an unbound placeholder and
    // `e.identify()` read as an unresolved method — byte-buddy's
    // `CollectionErasureMatcher<T extends Iterable<? extends
    // TypeDefinition>>.doMatch`-shaped false positive (J06005).
    // No JDK stub is loaded in this unit test, so `java.lang.Iterable` itself
    // resolves to `Error` regardless of this bug — a locally-declared
    // look-alike isolates the type-parameter-bound mechanism under test.
    let (mut db, sf) = TestDb::single_java(
        "interface Itr<E> { boolean hasNext(); E next(); } \
         interface Iter<E> { Itr<E> iterator(); } \
         interface Elem { Elem identify(); } \
         class Matcher<T extends Iter<? extends Elem>> { \
         boolean doMatch(T target) { \
         for (Elem e : target) { e.identify(); } return true; } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "e.identify() must resolve — the foreach element type must come from \
         T's declared bound Iterable<? extends Elem>, not an argument-less Iterable"
    );
}

#[test]
fn java_bare_inherited_field_resolves_inside_generic_enclosing_class() {
    let (mut db, sf) = TestDb::single_java(
        "class Comment { void touch() {} } \
         class Base { Comment comment; } \
         class Wrapper<T> extends Base { void f() { comment.touch(); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 0);
    assert!(!diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod));
}

#[test]
fn java_generic_method_binds_type_param_from_explicit_typed_lambda_against_functional_interface() {
    // `<R> R map(MyFunc<T, R> fn)` called with an explicitly-typed lambda
    // (`(Object x) -> (Data) x`). A lambda with all its parameter types
    // written explicitly always records its own type as Vlie's native
    // `TypeKind::Function` (Case A in `schedule_lambda`), regardless of the
    // parameter's own declared functional-interface type — so the solver
    // sees an `Applied(MyFunc, [T, R])` parameter type against a
    // `Function { params, ret }` argument, two shapes with nothing in common
    // until the parameter is taken as its function type (§18.2.1).
    // Without the SAM fallback, `R` got no binding at all and defaulted to
    // `Object`, so `.set(1)` on the call's result reported unresolved
    // (J06005) even though the lambda body's own cast to `Data` makes
    // `R = Data` unambiguous.
    let (mut db, sf) = TestDb::single_java(
        "interface MyFunc<T, R> { R apply(T t); } \
         class Data { void set(int x) {} } \
         class Box<T> { <R> R map(MyFunc<T, R> fn) { return null; } } \
         class Test { void f(Box<Object> b) { b.map((Object x) -> (Data) x).set(1); } }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "R must resolve to Data via the lambda's own inferred Function type, not fall back to Object"
    );
}

#[test]
fn refine_sam_return_type_arg_replaces_unconstrained_return_slot_with_body_type() {
    // Direct unit test of the helper a lambda's attribution calls after
    // inferring its body: an `Applied` SAM interface type whose return-type
    // argument slot is `Error` is recorded with the lambda body's own
    // concretely-inferred return type in that slot.
    let (mut db, sf) = TestDb::single_java("class T {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);

    let function_iface = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["MyFunc"]),
    );
    let param_ty = concrete_type(db.db(), "Param");
    let body_ty = concrete_type(db.db(), "Data");
    let error_ty = Type::new_error(db.db());
    let expected_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: function_iface,
            args: Box::new([TypeArg::Invariant(param_ty), TypeArg::Invariant(error_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let refined =
        refine_sam_return_type_arg(&ctx, expected_ty, error_ty, &InferTy::Resolved(body_ty));

    match refined.kind(db.db()) {
        TypeKind::Applied { args, .. } => {
            assert_eq!(
                args.len(),
                2,
                "refining must not change the interface's arity"
            );
            assert_eq!(
                type_arg_inner(&args[0]),
                Some(param_ty),
                "an already-concrete slot must be left untouched"
            );
            assert_eq!(
                type_arg_inner(&args[1]),
                Some(body_ty),
                "the unconstrained (Error) return slot must be refined from the body's inferred type"
            );
        }
        other => panic!("expected a refined Applied type, got {other:?}"),
    }
}

#[test]
fn refine_sam_return_type_arg_leaves_an_already_resolved_return_slot_untouched() {
    let (mut db, sf) = TestDb::single_java("class T {}");
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);

    let function_iface = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["MyFunc"]),
    );
    let param_ty = concrete_type(db.db(), "Param");
    let ret_ty = concrete_type(db.db(), "Ret");
    let expected_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: function_iface,
            args: Box::new([TypeArg::Invariant(param_ty), TypeArg::Invariant(ret_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let refined = refine_sam_return_type_arg(
        &ctx,
        expected_ty,
        ret_ty,
        &InferTy::Resolved(concrete_type(db.db(), "SomethingElse")),
    );

    assert_eq!(
        refined, expected_ty,
        "a real, already-resolved return type argument must never be overridden by the body"
    );
}

#[test]
fn java_sibling_default_method_call_threads_the_real_overloads_param_type_as_the_methodrefs_sam_target()
 {
    // vavr's `List.zipWithIndex()` (`default List<Tuple2<T, Integer>>
    // zipWithIndex() { return zipWithIndex(Tuple::of); }`, sibling to a
    // 1-param `zipWithIndex(BiFunction<...> mapper)`): the reference's target
    // is the 1-param sibling's `BiFn<T, Integer, C>`, the method the call's
    // arity selects, and a type-qualified reference (`Tuple::of`) against
    // that 2-param function type finds the static 2-arg `Tuple.of(A, B)`,
    // not the 1-arg `Tuple.of(A)` an unbound search's arity would name.
    let (mut db, sf) = TestDb::single_java(
        "class Tuple1<A> {} class Tuple2<A, B> {} \
         class Tuple { static <A> Tuple1<A> of(A a) { return null; } \
         static <A, B> Tuple2<A, B> of(A a, B b) { return null; } } \
         interface BiFn<A, B, C> { C apply(A a, B b); } \
         class Box<T> { Tuple2<T, Integer> zipWithIndex() { return zipWithIndex(Tuple::of); } \
         <C> C zipWithIndex(BiFn<T, Integer, C> mapper) { return null; } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 4, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "zipWithIndex() must resolve its own Tuple::of argument to the 2-arg \
         Tuple.of(A, B) via the 1-arg sibling's real BiFn<T, Integer, C> \
         param type, not fall back to the 0-arg sibling's empty signature \
         or the 1-arg static Tuple.of(A), got {diags:?}"
    );
}

#[test]
fn java_generic_vararg_binds_its_type_param_from_each_individually_passed_element() {
    // A trailing `T...` vararg parameter's own declared type is `T[]`, but a
    // call passing individual elements (`Box.of(a, b)`, not `Box.of(arr)`)
    // has *more* arguments than the method's own declared param list has
    // entries — a plain positional zip between params and args pairs at
    // most one argument against the vararg's own array-typed slot
    // (structurally mismatched against a bare element type), silently
    // dropping every other argument and leaving `T` with zero real
    // constraints (falling back to `Object`).
    let (mut db, sf) = TestDb::single_java(
        "class Elem {} class Box<T> {} \
         class Client { <T> Box<T> of(T... elements) { return null; } \
         Box<Elem> f(Elem a, Elem b) { return of(a, b); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        1,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "of"))
        .and_then(|(id, _)| result.expr_types.get(id));
    let arg_kind = call_ty.and_then(|t| match t.kind(db.db()) {
        TypeKind::Applied { args, .. } => args.first().and_then(|a| match a {
            TypeArg::Invariant(t) => Some(t.kind(db.db())),
            _ => None,
        }),
        _ => None,
    });
    assert!(
        matches!(
            arg_kind,
            Some(TypeKind::Applied { base, .. }) if base.fqn(db.db()).class_path.last().map(|s| s.as_str()) == Some("Elem")
        ),
        "Box.of(a, b) must bind T = Elem from its two Elem arguments, \
         not fall back to Object/Error, got {:?}",
        arg_kind
    );
}

#[test]
fn java_numeric_literal_suffixes_infer_their_own_distinct_primitive_type() {
    // Java/Kotlin numeric literal suffixes (`L`/`l`, `f`/`F`) were discarded
    // during HIR lowering — every int-family literal read as `int` and every
    // float-family literal as `double`, regardless of an explicit suffix
    // (`1L` inferred as `Int`, `.1f` as `Double`). `LiteralKind`/`InferTy` now
    // carry a distinct variant per suffix (`Int`/`Long`/`Float`/`Double`).
    let (mut db, sf) = TestDb::single_java(
        "class T { void f() { long l = 1L; float x = 2f; double d = 3.0; int i = 4; } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let literal_kinds: Vec<Option<TypeKind<'_>>> = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, vlie_hir_queries::Expr::Literal(_)))
        .map(|(id, _)| result.expr_types.get(id).map(|t| t.kind(db.db()).clone()))
        .collect();
    assert_eq!(
        literal_kinds,
        vec![
            Some(TypeKind::Primitive(vlie_type_model::PrimitiveType::Long)),
            Some(TypeKind::Primitive(vlie_type_model::PrimitiveType::Float)),
            Some(TypeKind::Primitive(vlie_type_model::PrimitiveType::Double)),
            Some(TypeKind::Primitive(vlie_type_model::PrimitiveType::Int)),
        ],
        "1L/2f/3.0/4 must each infer their own suffix-implied primitive type"
    );
}

#[test]
fn java_lambda_argument_to_a_generic_method_gets_the_receivers_own_type_arg_substituted() {
    // The lambda's parameter takes its type from the selected method's
    // formal with the receiver's type argument substituted for the class's
    // own type parameter (`Box<T>.map`'s `Function<? super T, ? extends U>`
    // through a `Box<Elem>`), so `t` is an `Elem` and `t.value()` inside the
    // body resolves (#274).
    let (mut db, sf) = TestDb::single_java(
        "class Elem { Elem value() { return null; } } \
         interface Fn<A, B> { B apply(A a); } \
         class Box<T> { <U> Box<U> map(Fn<? super T, ? extends U> f) { return null; } } \
         class Client { Box<Elem> b; void f() { b.map(t -> t.value()); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "t.value() inside the lambda must resolve — t's type (Elem) must \
         come from Box<Elem>'s own receiver argument, not stay an \
         unsubstituted enclosing-class type parameter, got {diags:?}"
    );
}

#[test]
fn java_call_prefers_an_inherited_arity_match_over_an_own_class_arity_mismatch() {
    // The per-class lookup fell back to *any* same-named member
    // when no declared arity matched, and `lookup_method_in_type` accepted
    // that fallback from the receiver's own class before ever searching the
    // supertype chain. vavr's `List` declares only `crossProduct(int power)`,
    // so the zero-argument `crossProduct()` inherited from `Seq` was shadowed
    // and the call silently took the wrong overload's return type. Here
    // `Sub` declares only `pick(int)`, while the `pick()` this call names is
    // `Base`'s.
    let (mut db, sf) = TestDb::single_java(
        "class Wrap {} class Other {} \
         interface Base { default Wrap pick() { return null; } } \
         interface Sub extends Base { Other pick(int power); } \
         class Client { Wrap f(Sub s) { return s.pick(); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(4),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id));
    let name = call_ty.and_then(|t| match t.kind(db.db()) {
        TypeKind::Applied { base, .. } => base.fqn(db.db()).class_path.last().cloned(),
        _ => None,
    });
    assert_eq!(
        name.as_deref(),
        Some("Wrap"),
        "s.pick() must resolve to Base's inherited zero-arg overload \
         returning Wrap, not Sub's own pick(int) returning Other"
    );
}

#[test]
fn java_call_prefers_an_applicable_inherited_overload_over_an_inapplicable_own_one() {
    // The companion to the arity case: `Sub` declares a same-named,
    // same-*arity* member the call's argument type cannot satisfy. A lone
    // arity match used to be accepted with no applicability check at all,
    // so it shadowed `Base`'s inherited overload that the call really
    // names — vavr's `List.crossProduct(int power)` hiding
    // `Seq.crossProduct(Iterable<? extends U>)` for a `crossProduct(seq)`
    // call.
    let (mut db, sf) = TestDb::single_java(
        "class Wrap {} class Other {} class Thing {}          interface Base { default Wrap pick(Thing t) { return null; } }          interface Sub extends Base { Other pick(int power); }          class Client { Wrap f(Sub s, Thing t) { return s.pick(t); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(5),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let call_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id));
    let name = call_ty.and_then(|t| match t.kind(db.db()) {
        TypeKind::Applied { base, .. } => base.fqn(db.db()).class_path.last().cloned(),
        _ => None,
    });
    assert_eq!(
        name.as_deref(),
        Some("Wrap"),
        "s.pick(t) must resolve to Base's applicable pick(Thing) returning          Wrap, not Sub's same-arity but inapplicable pick(int)"
    );
}

#[test]
fn java_method_ref_solves_its_own_type_params_from_the_target_sams_parameters() {
    // A method reference with a SAM target used to adopt that target type
    // verbatim. When the target's own return position is the *caller's*
    // still-unsolved type parameter — vavr's
    // `<R> Seq<R> yield(BiFn<? super A, ? super B, ? extends R>)` — echoing
    // it back tells the caller nothing, so `R` stayed `Error` and every use
    // of the result collapsed. The reference must instead describe the
    // method it names, with that method's own type parameters solved from
    // the SAM's parameter types (JLS §18.5.2), so `R` can be inferred from
    // it: `Pair::of` here must yield `Pair<Elem, Elem>`, giving `p.value()`
    // something to resolve against.
    let (mut db, sf) = TestDb::single_java(
        "class Elem { Elem value() { return null; } } \
         interface BiFn<A, B, C> { C apply(A a, B b); } \
         class Pair<X, Y> { static <X, Y> Pair<X, Y> of(X x, Y y) { return null; } } \
         class Box<T> { <R> Box<R> yield(BiFn<? super T, ? super T, ? extends R> f) { return null; } R2 pick() { return null; } } \
         class R2 {} \
         class Client { Box<Elem> b; void f() { b.yield(Pair::of); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(5),
        1,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let yield_ty = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .filter_map(|(id, _)| result.expr_types.get(id))
        .find_map(|t| match t.kind(db.db()) {
            TypeKind::Applied { base, args, .. }
                if base.fqn(db.db()).class_path.last().map(|s| s.as_str()) == Some("Box") =>
            {
                Some(args)
            }
            _ => None,
        });
    let arg_name = yield_ty
        .as_ref()
        .and_then(|args| args.first())
        .and_then(type_arg_inner)
        .and_then(|t| match t.kind(db.db()) {
            TypeKind::Applied { base, .. } => base.fqn(db.db()).class_path.last().cloned(),
            _ => None,
        });
    assert_eq!(
        arg_name.as_deref(),
        Some("Pair"),
        "b.yield(Pair::of) must infer Box<Pair<Elem, Elem>> — R solved from \
         the method reference's own return type, not left as Error"
    );
}

#[test]
fn java_bare_sibling_nested_type_name_resolves_through_the_enclosing_class() {
    // A simple type name written inside a nested class resolves against its
    // own nested types, then each *lexically enclosing* class's, working
    // outward (JLS §6.5.5/§6.4.1). The lookup only ever descended into the
    // owner itself, so a sibling nested type was unreachable — and ordinary
    // import resolution can never see a nested type that was never imported.
    // vavr's `Either.RightProjection.flatMap` declares
    // `Function<? super R, ? extends RightProjection<L, ? extends U>>`;
    // that bare `RightProjection` resolved to `Error`, leaving the method's
    // own `U` with nothing to bind against and collapsing the whole chain.
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); } \
         class Outer<L, R> { \
             static class Proj<L, R> { \
                 <U> Proj<L, U> flatMap(Fn<? super R, ? extends Proj<L, ? extends U>> f) { return null; } \
                 R take() { return null; } \
             } \
         } \
         class Elem { Elem self() { return null; } } \
         class Client { Elem f(Outer.Proj<String, Integer> p, Outer.Proj<String, Elem> q) { \
             return p.flatMap(i -> q).take(); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "p.flatMap(..).take() must resolve — the bare `Proj` in flatMap's \
         own parameter type is declared on the enclosing `Outer`, so U \
         solves to Elem instead of collapsing to Error, got {diags:?}"
    );
}

#[test]
fn java_parameterized_constructor_ref_keeps_its_qualifiers_type_arguments() {
    // `Box<Elem>::new` states its own result type outright. The parser
    // completes such a qualifier as a *name expression* with the
    // `TYPE_ARG_LIST` as a sibling rather than as a `CLASS_TYPE`, so lowering
    // took it as a receiver expression and the explicit `<Elem>` was dropped
    // — the reference produced a raw `Box`, leaving `<R>` in
    // `<R> R build(Maker<R> m)` unsolved. vavr's
    // `collect(ArrayList<Double>::new, ArrayList::add, ArrayList::addAll)`
    // then failed on every call chained off the result.
    let (mut db, sf) = TestDb::single_java(
        "class Elem { Elem self() { return null; } } \
         interface Maker<R> { R make(); } \
         class Box<T> { Box() {} T take() { return null; } } \
         class Client { \
             <R> R build(Maker<R> m) { return null; } \
             Elem f() { return build(Box<Elem>::new).take(); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "build(Box<Elem>::new).take() must resolve — the constructor \
         reference's qualifier keeps its <Elem> argument, so R solves to \
         Box<Elem>, got {diags:?}"
    );
}

#[test]
fn java_generic_call_argument_resolves_against_the_overload_its_type_params_fit() {
    // Soundness companion to JLS §18.5.1 per-candidate typing of poly
    // argument expressions: a generic method invocation passed to a call
    // with several same-arity overloads must still resolve to the one its
    // own type parameters can satisfy, and the speculative per-candidate
    // re-typing must not disturb that.
    //
    // This does not fail without that pass: the shape that regressed needs
    // the argument's own type parameter to be solved to a wrong *concrete*
    // type, which only the classpath path produces (an unconstrained
    // parameter there answers `Object` rather than an unresolved marker).
    // The JDK-free test harness cannot register a classpath member, so that
    // case is covered by the corpus instead — vavr's
    // `Map.unzip(Function.identity())`, where `Function` is a JDK type.
    let (mut db, sf) = TestDb::single_java(
        "class Elem {} \
         interface Fn<A, B> { B apply(A a); } \
         interface BiFn<A, B, C> { C apply(A a, B b); } \
         class Ident { static <T> Fn<T, T> identity() { return null; } } \
         class Box<K> { \
             void take(BiFn<? super K, ? super K, Elem> f) {} \
             void take(Fn<? super K, ? extends K> f) {} \
             void go() { take(Ident.identity()); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 4, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "take(Ident.identity()) must resolve to the Fn overload — the \
         argument's own <T> is solvable only from the candidate being \
         tested, got {diags:?}"
    );
}

/// The type argument of the (single) `Expr::ClassLiteral` in `sf`'s
/// `member_index`-th member of top-level item 0 — `Foo` for `Foo.class`.
fn class_literal_arg_is_error(
    db: &dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
    member_index: u32,
) -> bool {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        member_index,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let result = crate::infer_compat::inference(db, func);
    for (id, expr) in bwsm.body.exprs.iter() {
        if matches!(expr, vlie_hir_queries::Expr::ClassLiteral(_))
            && let Some(t) = result.expr_types.get(id)
            && let TypeKind::Applied { args, .. } = t.kind(db)
        {
            return args
                .iter()
                .filter_map(type_arg_inner)
                .any(|a| matches!(a.kind(db), TypeKind::Error));
        }
    }
    panic!("fixture must contain a class literal whose type resolved");
}

/// ADR-0762: inference records the type each type name in an expression
/// names, the middle segment of a qualified one included, and the class a
/// class literal names, which is a value and so stands for no type.
#[test]
fn java_type_names_in_an_expression_record_their_types() {
    let (mut db, sf) = TestDb::single_java(
        "class Outer { static class Inner { static final int CONST = 1; } \
         Object f() { int c = Outer.Inner.CONST; return Inner[].class; } }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        1,
    );
    let bwsm = vlie_hir_queries::function_body(db, func);
    let result = crate::infer_compat::inference(db, func);
    let names = |tid: vlie_salsa::TypeId<'_>| tid.fqn(db).class_path.join(".");
    let mut seen = Vec::new();
    for (id, expr) in bwsm.body.exprs.iter() {
        let recorded = result.type_name(id);
        match expr {
            vlie_hir_queries::Expr::FieldAccess { name, .. } if name == "Inner" => {
                assert_eq!(
                    result.named_type(id).map(names).as_deref(),
                    Some("Outer.Inner")
                );
                seen.push("Outer.Inner");
            }
            vlie_hir_queries::Expr::FieldAccess { name, .. } if name == "CONST" => {
                assert_eq!(recorded, None, "a field names no type");
            }
            vlie_hir_queries::Expr::ClassLiteral(_) => {
                assert!(
                    matches!(recorded, Some(vlie_hir_queries::TypeName::ClassLiteral(t)) if names(t) == "Outer.Inner"),
                    "the class literal names its element class"
                );
                assert_eq!(result.named_type(id), None, "a class literal is a value");
                seen.push("Inner[].class");
            }
            _ => {}
        }
    }
    assert_eq!(seen, ["Outer.Inner", "Inner[].class"]);
}

#[test]
fn java_class_literal_prefers_the_enclosing_class_nested_type() {
    // JLS §6.5.5: a simple type name in expression position resolves through
    // the enclosing class's own nested types before the import map. The
    // class-literal arm took the import-map-only path, so `Bean.class` typed
    // as `Class<Error>` as soon as any *other* workspace file also declared a
    // nested `Bean` — test corpora are full of such names. A generic call
    // taking it (`mapper.readValue(json, Bean.class)`) then had nothing to
    // solve `T` from, and every method on the result reported J06005.
    let mut db = TestDb::new();
    let (sf, _) =
        db.add_java("class Holder { static class Bean {} void f() { Object o = Bean.class; } }");
    db.add_java("class Other { static class Bean {} }");
    db.seal_workspace();
    assert!(
        !class_literal_arg_is_error(db.db(), sf, 1),
        "`Bean.class` must resolve to the enclosing class's own nested `Bean`, \
         not `Class<Error>`, when another file declares a same-named nested type"
    );
}

#[test]
fn java_qualified_sibling_nested_type_resolves_through_the_enclosing_class_chain() {
    // `Immutable.Builder` names a nested type through a qualifier (`Immutable`)
    // that is itself only a *member* of the enclosing class `T` — never
    // imported, never a top-level type of the package. Ordinary import/package
    // resolution cannot see such a qualifier at any step, so `builder()`'s
    // declared return type collapsed to `Error` and every call chained onto it
    // (`.id(1).build()`) reported J06005. `f` is member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           void f() { Immutable.builder().id(1).build(); } \
           static final class Immutable { \
             static Immutable.Builder builder() { return new Immutable.Builder(); } \
             static final class Builder { \
               Builder id(int v) { return this; } \
               Immutable build() { return new Immutable(); } \
             } \
           } \
         }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "a chained call on a method whose return type is a qualified sibling \
         nested type must resolve, not report J06005"
    );
}

#[test]
fn java_qualified_sibling_nested_type_in_a_cast_is_not_reported_unresolved() {
    // `(Outer.Inner) x` names a nested type through a qualifier (`Outer`) that
    // is a member of the enclosing class `T` — invisible to import/package
    // resolution, which is all J06007's own check consulted, so it fired even
    // though inference resolved the cast type fine. `f` is member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           Object f(Object x) { return (Outer.Inner) x; } \
           static class Outer { static class Inner {} } \
         }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef),
        "a cast to a qualified nested type reached through the enclosing class \
         must not report J06007"
    );
}

#[test]
fn java_qualified_nested_class_literal_is_not_class_of_error() {
    // `Enhance.InvokeSuper.class` names its type through a qualifier
    // (`Enhance`) that is a member of the enclosing class — the shape
    // byte-buddy's `HashCodeAndEqualsPlugin` writes. The class-literal arm
    // only consulted the enclosing class's nested types for a *simple* name,
    // so the qualified form typed as `Class<Error>`. `f` is member 1 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           static class Enhance { enum InvokeSuper { ALWAYS } } \
           void f() { Object o = Enhance.InvokeSuper.class; } \
         }",
    );
    db.seal_workspace();
    assert!(
        !class_literal_arg_is_error(db.db(), sf, 1),
        "`Enhance.InvokeSuper.class` must resolve through the enclosing \
         class's own nested types, not type as `Class<Error>`"
    );
}

#[test]
fn java_non_generic_type_is_not_raw_for_its_parameterized_supertype() {
    // `interface MyList extends SList<A>` has no type parameters, so it is not
    // a *raw* type — §4.8's unchecked conversion does not apply and its
    // supertype's argument is fixed at `A`. Treating every argument-less type
    // as raw made the escape hatch accept any parameterization, so both
    // overloads below matched and the call read as ambiguous: byte-buddy's
    // `makeInterface(new TypeList.Generic.ForLoadedTypes(…))` and
    // `prioritize(new TypeList.ForLoadedTypes(…))` are exactly this shape.
    // `pick` is member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           String pick(MyList l) { return a(l); } \
           static String a(SList<? extends Unrelated> l) { return \"unrelated\"; } \
           static String a(SList<? extends B> l) { return \"b\"; } \
         } \
         interface B {} \
         interface A extends B {} \
         interface Unrelated {} \
         interface SList<E> {} \
         interface MyList extends SList<A> {}",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
        "only the `? extends B` overload accepts a `SList<A>`, so the call is \
         not ambiguous, got {diags:?}"
    );
}

#[test]
fn java_field_access_on_an_unresolved_receiver_stays_unknown() {
    // A field read through a name that does not resolve (`R.id.thing`, where
    // `R` is an absent aapt-generated class) typed as `Object` — an invented
    // fact. Passing it to a real parameter then contradicted that parameter's
    // type, so byte-buddy's Android module drew an argument-mismatch report
    // beside the unresolved-qualifier one it already had. `f` is member 1 of
    // `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           static void takesInt(int value) {} \
           static void f() { takesInt(R.id.thing); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch)
            && !diags.contains(&vlie_diagnostics::DiagnosticKind::NoApplicableOverload),
        "an unresolved receiver's field access must stay unknown, not read as \
         `Object` and contradict the parameter, got {diags:?}"
    );
    assert!(
        diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment),
        "the unresolved qualifier itself must still be reported, got {diags:?}"
    );
}

#[test]
fn java_record_component_is_readable_as_a_private_field() {
    // JLS 8.10.3: every record component also declares a `private final` field
    // of the same name. `r.fieldName` is legal wherever private access is —
    // here from the enclosing class, a nest-mate — but only the accessor
    // method was synthesized, so the field read reported J06006. `use` is
    // member 0 of `T`.
    let (mut db, sf) = TestDb::single_java(
        "class T { \
           String use(Rec r) { return r.fieldName; } \
           record Rec(String fieldName) {} \
         }",
    );
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::UnresolvedField),
        "a record component read as a field from a nest-mate must resolve, not report J06006"
    );
}

#[test]
fn java_array_creation_with_an_unsized_trailing_dimension_has_the_full_rank() {
    // JLS 15.10.1: `new int[n][]` creates a rank-2 array from one sized
    // dimension. The trailing `[]` pair carries no expression, so it was
    // invisible to lowering and the creation typed as `int[]` — every
    // `int[][] x = new int[n][]` then reported J08001. `f` is member 0.
    let (mut db, sf) =
        TestDb::single_java("class T { void f(int n) { int[][] a = new int[n][]; } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "`new int[n][]` must type as int[][], not int[]"
    );
}

#[test]
fn java_array_creation_element_type_resolves_through_the_enclosing_class() {
    // JLS §6.5.5: a member type declared by the enclosing class shadows a
    // same-package top-level type of the same simple name. `new Item[]{...}`'s
    // element-type resolution (`Expr::ArrayNew` in `walk/expr.rs`) used to call
    // the owner-blind `resolve_type_ref_impl`, unlike every other type-reference
    // position (locals, params, casts), which all resolve through
    // `resolve_type_ref_with_owner`. With an unrelated same-package top-level
    // `Item` also in scope, the declared-type side (`Item[] xs`, owner-aware)
    // correctly bound `Owner`'s own nested `Item`, while the array-creation
    // side silently bound the *other* top-level `Item` — two distinct `TypeId`s
    // that both print as `Item[]`, misreporting a self-evidently correct
    // assignment as `J08001`. This is exactly the shape jackson-databind's test
    // tree hits with two dozen unrelated nested classes all named `Animal`.
    let mut db = TestDb::new();
    db.add_java("class Item {}");
    let (sf, _) = db.add_java(
        "class Owner { static class Item {} \
           void f() { Item[] xs = new Item[]{ new Item() }; } \
         }",
    );
    db.seal_workspace();
    // `Owner`'s raw member order is `[Item (nested type), f (method)]` —
    // `member_index` is the raw position, not a decl-kind-skipping rank
    // (`member_index_accounts_for_a_preceding_nested_type` in vlie-declaration-index), so
    // `f` is member 1.
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "`new Item[]` inside `Owner` must bind `Owner.Item`, not an unrelated top-level `Item`"
    );
}

#[test]
fn java_string_concatenation_with_a_non_string_left_operand_types_as_string() {
    // JLS §15.18.1: `+` is string concatenation when *either* operand is a
    // `String`. The numeric path fell back to the left operand's type for any
    // non-primitive pair, so `"x" + n` was right by accident and `n + ".9"`
    // typed as `long` — every `String s = n + ".9";` reported J08001.
    // `f` is member 0 of `T`.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String extends Object {}");
    let (sf, _) = db.add_java("class T { void f(long n) { String s = n + \".9\"; } }");
    db.seal_workspace();
    assert!(
        !infer_diagnostics_at(db.db(), sf, 0, 0)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "`n + \".9\"` must type as String, not long"
    );
}

#[test]
fn java_nested_generic_arguments_bounded_from_below_widen_instead_of_conflicting() {
    // JLS §18.5.2: a nested generic call is a poly expression — its own type
    // parameters belong to whichever invocation it is an argument to, and
    // javac keeps them in one shared inference context until both calls are
    // solved together. So a type parameter each nested call could only bound
    // from *below* must not be minimized first: `ofLower(new A())` is a
    // `Box<S>` for any `S :> A`, and the enclosing `two` is entitled to pick
    // `Object` for both arguments at once.
    //
    // Verified against a real JDK 21 javac, whose own behavior draws the line
    // in exactly this place, not at varargs: `two(ofLower(new A()),
    // ofLower(new B()))` compiles, while the same call with arguments whose
    // type is already fixed — `two(Box<A>, Box<B>)`, which
    // `IncompatibleInferenceBounds`'s own gold fixture pins — is rejected for
    // "incompatible equality constraints". Minimizing each nested call's own
    // variable first turned the first shape into the second, so vavr's
    // `Match(...).of(Case($(anyOf(instanceOf(Either.LeftProjection.class),
    // instanceOf(Either.RightProjection.class), ...)), ...))` reported J10002.
    //
    // `f` is member 2 of `Client` (top-level index 3).
    let (mut db, sf) = TestDb::single_java(
        "class Box<U> {} \
         class A {} \
         class B {} \
         class Client { \
             static <T> Box<T> ofLower(T t) { return null; } \
             static <X> Box<X> two(Box<X> p, Box<X> q) { return p; } \
             Box<Object> f() { return two(ofLower(new A()), ofLower(new B())); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 3, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "each nested call's own T is bounded only from below, so X must widen to \
         their least upper bound rather than having to equal both A and B, got {diags:?}"
    );
}

#[test]
fn java_member_signature_resolves_a_sibling_nested_type_by_simple_name() {
    // JLS §6.5.5.1: a simple type name in a member's signature resolves
    // through the lexical scope, which includes the member types of every
    // enclosing type — so `Composable` inside `Impl.Composable` is
    // `Impl.Composable`, not something the file's imports have to supply.
    //
    // A candidate's parameter types were resolved with the declaring file's
    // import map but no notion of the declaring *type*, so a parameter naming
    // a type nested in the same enclosing scope came back `Error`. Both
    // `andThen` overloads then had indistinguishable parameters, most-specific
    // ranking (§15.12.2.5) had nothing to separate them, declaration order
    // won, and the call typed as the less specific `Impl` — whereupon the next
    // `.andThen(..)` in the chain found no such method at all.
    //
    // byte-buddy's `Implementation.Composable` is the shape, and
    // `MethodCall.invoke(..).andThen(..).andThen(..)` the use.
    //
    // `f` is member 0 of `Client` (top-level index 1).
    let (mut db, sf) = TestDb::single_java(
        "interface Impl { \
             interface Composable extends Impl { \
                 Impl andThen(Impl i); \
                 Composable andThen(Composable c); \
             } \
         } \
         class Client { \
             Impl.Composable f(Impl.Composable c, Impl.Composable fa) { return c.andThen(fa); } \
         }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 1, 0)
            .map(|(c, _)| c)
            .as_deref(),
        Some("Composable"),
        "`andThen(Composable)` is the more specific overload, so the call types \
         as `Composable`; `Impl` means its parameter never resolved"
    );
}

#[test]
fn java_generic_member_signature_resolves_a_nested_type_by_simple_name() {
    // The same §6.5.5.1 lexical scope as
    // `java_member_signature_resolves_a_sibling_nested_type_by_simple_name`,
    // for a declaring type that has type parameters. That took a different
    // branch, which passed no enclosing type at all, so the lexical walk had
    // nothing to climb and `Composable<T>` resolved to `Error` exactly as the
    // non-generic case had.
    //
    // `f` is member 0 of `Client` (top-level index 1).
    let (mut db, sf) = TestDb::single_java(
        "interface Impl { \
             interface Composable<T> extends Impl { \
                 Impl andThen(Impl i); \
                 Composable<T> andThen(Composable<T> c); \
             } \
         } \
         class Client { \
             Impl.Composable<String> f(Impl.Composable<String> c, Impl.Composable<String> fa) { \
                 return c.andThen(fa); \
             } \
         }",
    );
    db.seal_workspace();
    assert_eq!(
        only_call_type_names(&db, sf, 1, 0)
            .map(|(c, _)| c)
            .as_deref(),
        Some("Composable"),
        "a declaring type's own type parameters must not cost its signature the \
         lexical scope its nested type names resolve through"
    );
}

#[test]
fn java_nested_generic_argument_widens_despite_its_own_declared_bound() {
    // The same §18.5.2 widening as the test above, on a type parameter that
    // declares a bound. §18.1.3 seeds every inference variable with its
    // declared bound as an upper bound, so "bounded from below only" must mean
    // "nothing the *call* imposes caps it" — a declared bound caps every
    // variable there has ever been, `<T>` included (implicitly `Object`), and
    // reading it as a ceiling makes no variable negotiable the moment anyone
    // writes the bound out.
    //
    // That is not hypothetical spelling: vavr writes `<T extends @Nullable
    // Object>` on every one of these, so `Predicates.anyOf(instanceOf(..),
    // instanceOf(..))` kept reporting J10002 while the identical unbounded
    // shape had been fixed.
    //
    // javac (JDK 21) draws the line where this test does: with
    // `Cls<? extends T>` it widens to the least upper bound, and it does so
    // within a real bound too — `<T extends Number>` over `Integer`/`Double`
    // compiles.
    //
    // `widen` is member 2 of `Client` (top-level index 5).
    let (mut db, sf) = TestDb::single_java(
        "class Bound {} \
         class A extends Bound {} \
         class B extends Bound {} \
         interface Pred<T> {} \
         class Cls<T> {} \
         class Client { \
             static <T extends Bound> Pred<T> inst(Cls<? extends T> c) { return null; } \
             static <T extends Bound> Pred<T> any(Pred<T> a, Pred<T> b) { return null; } \
             void widen(Cls<A> ca, Cls<B> cb) { any(inst(ca), inst(cb)); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 5, 2);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "a declared bound caps a variable, it does not pin it, so `inst`'s T \
         stays negotiable and `any`'s T widens to `Bound`, got {diags:?}"
    );
}

#[test]
fn java_nested_generic_argument_an_invariant_position_pins_still_conflicts() {
    // The other side of the line, and the reason the fix above keys on what
    // pins a variable rather than on what caps it. `Cls<T>` is invariant, so
    // each nested call's own T is fixed by equality to `A` and to `B`, and no
    // widening is available to the enclosing call: javac (JDK 21) rejects this
    // exact shape with "inference variable T#2 has incompatible equality
    // constraints A,B". Treating every nested call as negotiable would trade
    // this true positive for silence.
    //
    // `pinned` is member 2 of `Client` (top-level index 5).
    let (mut db, sf) = TestDb::single_java(
        "class Bound {} \
         class A extends Bound {} \
         class B extends Bound {} \
         interface Pred<T> {} \
         class Cls<T> {} \
         class Client { \
             static <T extends Bound> Pred<T> instExact(Cls<T> c) { return null; } \
             static <T extends Bound> Pred<T> any(Pred<T> a, Pred<T> b) { return null; } \
             void pinned(Cls<A> ca, Cls<B> cb) { any(instExact(ca), instExact(cb)); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 5, 2);
    assert!(
        diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "an invariant `Cls<T>` pins each nested T by equality, so this stays the \
         conflict javac reports, got {diags:?}"
    );
}

#[test]
fn java_block_lambda_return_statements_inform_the_callees_type_parameter() {
    // Java lambda syntax carries no return-type annotation, and a block body
    // that ends in statements rather than a tail expression types as `Unit`
    // (correct — a block is not itself a value, JLS). But that same `Unit`
    // silently discarded every `return`'s real value, so a candidate whose
    // return-position type parameter can only be solved from a block-bodied
    // lambda's body never received it: `T` here is bound twice — once from
    // `seed` (a `Pair`), once (wrongly, as `Unit`) from the lambda's own
    // "return type" — and the two contradicted each other.
    //
    // This is vavr's `Stream.iterate(seed, (Tuple4<...> t) -> { if (...) {
    // return Tuple.of(...); } else { return Tuple.of(...); } })`.
    //
    // `g` is member 1 of `Client` (top-level index 2).
    let (mut db, sf) = TestDb::single_java(
        "interface Fn<A, B> { B apply(A a); } \
         class Pair { int a; int b; Pair(int a, int b) { this.a = a; this.b = b; } } \
         class Client { \
             static <T> T iterate(T seed, Fn<T, T> f) { return seed; } \
             Pair g(boolean cond) { \
                 return iterate(new Pair(0, 1), (Pair p) -> { \
                     if (cond) { return new Pair(p.a, p.b); } \
                     else { return new Pair(p.b, p.a); } \
                 }); \
             } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
        "the lambda's own return statements must inform T as Pair, not \
         contradict the seed argument's own Pair binding, got {diags:?}"
    );
}

#[test]
fn java_block_lambda_that_cannot_complete_normally_leaves_the_return_variable_free() {
    // JLS §15.27.2: a block lambda body is *value-compatible* if it cannot
    // complete normally (§14.21) and every `return` in it has an expression.
    // `{ while (true) { } }` cannot complete normally and has no `return` at
    // all, so it is value-compatible with every function type — and §18.2.1
    // makes the consequence exact: ‹LambdaExpression → T› reduces to a
    // constraint per *result expression*, and a body with none reduces to
    // `true`. The lambda says nothing about `R`, which then falls to its own
    // declared bound (§18.1.3/§18.4), exactly as javac infers it.
    //
    // Vlie typed the body as its `Expr::Block`'s own type instead — `Unit`,
    // there being no tail expression — and carried that into the lambda's
    // recorded function type, so `Sup<? extends R>` bound `R = Unit` and the
    // declared bound rejected it (J10003). This is vavr's
    // `Function0.lift(() -> { while(true); })` and, in the `throw` form, its
    // `Try.withResources(...).of(i -> { throw new Error(); })` and
    // `Either.map(v -> { throw new IllegalStateException(); })` — eleven of
    // the twelve diagnostics the project had.
    //
    // Top-level items: Bound=0, Sup=1, Box=2, Client=3; `diverging` is
    // member 1 of `Client` and `targetTyped` member 2.
    let (mut db, sf) = TestDb::single_java(
        "class Bound {} \
         interface Sup<T> { T get(); } \
         class Box<T> {} \
         class Client { \
             static <R extends Bound> Box<R> lift(Sup<? extends R> s) { return null; } \
             void diverging() { lift(() -> { while (true) { } }); } \
             void targetTyped() { Box<Bound> b = lift(() -> { while (true) { } }); } \
         }",
    );
    db.seal_workspace();

    // Nothing else constrains R here, so it resolves to its declared bound,
    // rather than the `Unit` that violated it.
    assert_eq!(
        only_call_type_names(&db, sf, 3, 1),
        Some(("Box".to_string(), Some("Bound".to_string()))),
        "a body that cannot complete normally must leave R to its declared bound"
    );
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 1)
            .contains(&vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds),
        "a value-compatible lambda body must not bind R to a type its declared \
         bound rejects"
    );

    // And *free* is the operative word: `Never` is a vacuous lower bound, so a
    // target type still solves R. Were the lambda pinning R instead, this
    // would report a mismatch rather than agreeing with the target.
    assert_eq!(
        only_call_type_names(&db, sf, 3, 2),
        Some(("Box".to_string(), Some("Bound".to_string()))),
        "an assignment target must still drive R through a diverging lambda"
    );
    assert!(
        !infer_diagnostics_at(db.db(), sf, 3, 2)
            .contains(&vlie_diagnostics::DiagnosticKind::TypeMismatch),
        "R solved from the target must match the target"
    );
}

#[test]
fn java_void_compatible_block_lambda_still_returns_unit() {
    // The other half of JLS §15.27.2, and the reason the fix above keys on
    // "cannot complete normally" rather than on "has no `return` statement":
    // `{ int x = 1; }` also has no result expression, but it *can* complete
    // normally, so it is void-compatible and its return type genuinely is
    // `void`. Treating every result-expression-less body as unconstrained
    // would silently drop that, and every `Runnable`/`Consumer` lambda in the
    // corpus takes this shape.
    //
    // A bare `return;` is the same half of §15.27.2 reached the other way: the
    // rule asks that *every* return carry an expression, so one that does not
    // keeps the body void-compatible even though a `return` — like a `throw` —
    // cannot complete normally. `() -> { return; }` is a `Runnable`, not a
    // function that never returns.
    //
    // Top-level items: Run=0, Client=1; `voidLambda` is member 1 of `Client`
    // and `bareReturn` member 2.
    let (mut db, sf) = TestDb::single_java(
        "interface Run { void go(); } \
         class Client { \
             static void run(Run r) {} \
             void voidLambda() { run(() -> { int x = 1; }); } \
             void bareReturn() { run(() -> { return; }); } \
         }",
    );
    db.seal_workspace();
    for (member, shape) in [(1, "{ int x = 1; }"), (2, "{ return; }")] {
        let diags = infer_diagnostics_at(db.db(), sf, 1, member);
        assert!(
            diags.is_empty(),
            "the void-compatible body `{shape}` still types as `void` and must \
             stay silent, got {diags:?}"
        );
    }
}

#[test]
fn java_unconstrained_method_type_param_resolves_to_its_declared_bound() {
    // JLS §18.1.3: the initial bound set gives every inference variable its
    // declared bound (`αi <: Bi`); §18.4 then instantiates a variable with no
    // proper lower bound to the glb of its upper bounds. So a method type
    // parameter that no argument, receiver or expected type constrains still
    // resolves — to its own bound, not to nothing.
    //
    // `rebuild()`'s `M` and `B` are constrained by nothing but their own
    // (F-bounded) declarations, so both collapsed to `Error`, the whole
    // `Builder<M, B>` return type with them, and every call chained off it
    // read as unresolved. This is jackson-databind's
    // `mapper.rebuild().disable(...).build()` — the same shape every
    // self-typed builder API uses.
    //
    // `chain` is member 0 of `Client` (top-level index 2).
    let (mut db, sf) = TestDb::single_java(
        "class Mapper {} \
         abstract class Builder<M extends Mapper, B extends Builder<M, B>> { \
             abstract M build(); \
             B enable(int flag) { return null; } \
         } \
         class Client { \
             <M extends Mapper, B extends Builder<M, B>> Builder<M, B> rebuild() { return null; } \
             Mapper chain() { return rebuild().enable(1).build(); } \
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 2, 1);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "rebuild() must type as Builder<Mapper, ..>, so .enable(1).build() \
         resolves — M and B fall back to their declared bounds, got {diags:?}"
    );
}

#[test]
fn implicit_self_type_args_for_owner_substitutes_through_a_reparameterizing_chain() {
    // JLS §15.12.1: an unqualified method invocation is invoked on `this`, so
    // a member declared on `owner` reaches the enclosing type's own class
    // type parameters only after being reparameterized along the path from
    // the enclosing type down to `owner` — never as `owner`'s bare, declared
    // placeholders.
    //
    // This is vavr's `HashMap<K, V>` calling its own inherited
    // `Value<T>.toJavaMap(...)`: `owner` is `Value`, and `T` is `Value`'s own
    // placeholder — but reached from a `Box<K, V>` implementing
    // `Map<K, V> extends Traversable<Tuple2<K, V>> extends Value<T>`, `T` is
    // actually `Tuple2<K, V>`. Every reader of an implicit-self member
    // call's parameter or return types substitutes through this helper, so
    // an argument of type `Tuple2<K, V>` meets a declared `Function<? super
    // T, ...>` parameter: `HashMap.toJavaMap()`'s own
    // `toJavaMap(java.util.HashMap::new, t -> t)` applies.
    //
    // `self` is member 0 of `Value` (top-level index 0); `f` is member 0 of
    // `Box` (top-level index 4).
    let (mut db, sf) = TestDb::single_java(
        "interface Value<T> { default T self() { return null; } } \
         interface Traversable<T> extends Value<T> {} \
         class Tuple2<A, B> {} \
         interface MapI<K, V> extends Traversable<Tuple2<K, V>> {} \
         class Box<K, V> implements MapI<K, V> { void f() {} }",
    );
    db.seal_workspace();
    let value_ctx = ctx_for_member(db.db(), sf, 0, 0);
    let value_tid = crate::infer_compat::walk::resolve::enclosing_owner_type_id(&value_ctx)
        .expect("Value must have an owner id");
    let box_ctx = ctx_for_member(db.db(), sf, 4, 0);

    let solved =
        crate::infer_compat::walk::resolve::implicit_self_type_args_for_owner(&box_ctx, value_tid)
            .expect("Value's own T must be substitutable through Box's supertype chain");

    let pr = box_ctx.type_printer();
    assert_eq!(
        solved
            .iter()
            .map(|t| pr.display_type(*t))
            .collect::<Vec<_>>(),
        vec!["Tuple2<K, V>".to_string()],
        "Value's T, reached from Box<K, V>, must resolve to Tuple2<K, V> — \
         Box's own type parameters, not Value's bare placeholder"
    );
}

/// The type recorded for the initializer of the only local declaration in the
/// `member`-th member of the `top_level`-th item, printed.
fn only_local_init_type(
    db: &TestDb,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member: u32,
) -> Option<String> {
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .and_then(|(id, _)| result.expr_types.get(id))?;
    let ctx_printer = ctx_for_member(db.db(), sf, top_level, member);
    Some(ctx_printer.type_printer().display_type(ty))
}

#[test]
fn kotlin_trailing_lambda_pairs_with_the_callees_last_parameter() {
    // A Kotlin trailing lambda fills the callee's *last* parameter, whatever
    // defaults the leading ones take. A classfile records no default
    // information (Kotlin puts it in a synthetic `$default` bridge plus
    // `@Metadata` flags, neither decoded), so a positional zip paired the
    // lambda with parameter 0: `runBlocking { 42 }` matched its lambda
    // against `CoroutineContext` and never constrained the callee's own `T`,
    // typing the call as `Object!` (mockito's `SuspendTest`, K11003).
    //
    // Pins `argument_pairs` directly: the shape only arises for a *classpath*
    // callee with default parameters, which `TestDb` cannot declare.
    let (mut db, sf) = TestDb::single_kotlin("fun f() { }");
    db.seal_workspace();
    let ctx = ctx_for_member(db.db(), sf, 0, 0);
    let lambda = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let other = Type::new(
        db.db(),
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int),
        Nullability::NotNull,
    );
    let pairs =
        crate::infer_compat::walk::solve::argument_pairs(&ctx, &[other, lambda], &[lambda], false);
    assert_eq!(
        pairs,
        vec![(lambda, lambda)],
        "a single trailing-lambda argument must pair with the last parameter, \
         not with the first"
    );
}

#[test]
fn kotlin_expression_bodied_method_infers_its_return_type_through_a_receiver() {
    // `fun v() = 42` declares no return type; its type is the body tail's.
    // The receiver-based call path defaulted an absent return type to `Unit`
    // — the rule only a Java `void` method obeys — so every cross-class call
    // to an expression-bodied Kotlin function typed as `Unit`.
    //
    // Top-level items: Holder=0, Caller=1.
    let (mut db, sf) = TestDb::single_kotlin(
        "class Holder { fun v() = 42 }\n\
         class Caller { fun c(h: Holder) { val x = h.v() } }\n",
    );
    db.seal_workspace();
    assert_eq!(
        only_local_init_type(&db, sf, 1, 0).as_deref(),
        Some("Int"),
        "`h.v()` must take the expression body's own type, not Unit"
    );
}

#[test]
fn kotlin_companion_function_resolves_through_the_containing_class_name() {
    // `C.f()` is shorthand for `C.Companion.f()`: the member is declared on
    // the companion, never on the class, so the call has to hop to the
    // companion type before looking it up.
    //
    // Top-level items: Holder=0, Caller=1.
    let (mut db, sf) = TestDb::single_kotlin(
        "class Holder { companion object { fun make(): Holder = Holder() } }\n\
         class Caller { fun c() { val x = Holder.make() } }\n",
    );
    db.seal_workspace();
    assert_eq!(
        only_local_init_type(&db, sf, 1, 0).as_deref(),
        Some("Holder"),
        "`Holder.make()` must resolve against Holder's companion object"
    );
}

#[test]
fn java_sam_parameter_type_resolves_in_the_interfaces_own_file() {
    // JLS §6.5: the SAM's declared parameter type is a name written in the
    // *interface's* file, so it resolves against that file's imports. Using
    // the lambda's file left the parameter `Error` whenever the caller had no
    // reason to import the parameter's own type, and every member call on the
    // lambda parameter then reported J06005.
    let mut db = TestDb::new();
    db.add_java("package arg; public class Invocation { public String name() { return null; } }");
    db.add_java(
        "package sam; import arg.Invocation; \
         public interface Answer { String answer(Invocation invocation); }",
    );
    let (sf, _) = db.add_java(
        "package use; import sam.Answer; \
         class Caller { void c() { Answer a = i -> i.name(); } }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 0);
    assert!(
        !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedMethod),
        "the lambda parameter must be typed `arg.Invocation` from the \
         interface's own imports, got {diags:?}"
    );
}

#[test]
fn java_wildcard_receiver_capture_reaches_a_method_type_parameters_bound() {
    // JLS §5.1.10: `Nest<?>`'s `?` captures to `K`'s declared bound, and a
    // method type parameter bounded *by* `K` inherits that. Substituting the
    // wildcard with `Object` instead typed `<O extends K> List<O>` as
    // `List<Object>` — mockito's `ReturnsGenericDeepStubsTest`, J08001.
    //
    // Top-level items: Marker=0, Box=1, Nest=2, T=3.
    let (mut db, sf) = TestDb::single_java(
        "interface Marker {} \
         class Box<A> { A get() { return null; } } \
         interface Nest<K extends Marker> { <O extends K> Box<O> boxed(); } \
         class T { Marker f(Nest<?> n) { return n.boxed().get(); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    // The outer `.get()` call is the last one recorded for the body.
    let ty = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, vlie_hir_queries::Expr::Call { .. }))
        .filter_map(|(id, _)| result.expr_types.get(id))
        .next_back();
    // `O` solves to the receiver's capture of `K` (ADR-0610), whose upper
    // bound is `Marker`.
    assert_eq!(
        ty.map(|t| t.capture_upper_bound(db.db()))
            .and_then(|t| class_name(db.db(), t))
            .as_deref(),
        Some("Marker"),
        "`n.boxed()` through `Nest<?>` must carry `K`'s bound into `O`, not \
         collapse to Object"
    );
}

#[test]
fn a_vararg_parameter_expands_to_one_expected_type_per_argument() {
    // A vararg method declares one parameter for its trailing slot however
    // many elements a call passes, while every expected-type consumer is
    // aligned with the *arguments*. Without the expansion each position past
    // the first gets nothing — fatal for a lambda, which has no type without
    // a target (AssertJ's `extracting(x -> …, x -> …)`, J06005 on the whole
    // chain after it).
    let (mut db, _sf) = TestDb::single_java("class T { void f() {} }");
    db.seal_workspace();
    let int_ty = Type::new(
        db.db(),
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int),
        Nullability::NotNull,
    );
    let elem = Type::new(
        db.db(),
        TypeKind::Applied {
            base: TypeId::new(
                db.db(),
                DeclOrigin::Error,
                FqName::from_segments("p", &["Elem"]),
            ),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let vararg = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);

    // Three arguments into `f(int, Elem...)`: the fixed slot, then the
    // vararg's *element* type once per remaining argument.
    let db = db.db();
    let expand = |declared, vararg, count, last| {
        crate::infer_compat::walk::func::expand_vararg_params(db, declared, vararg, count, last)
    };
    assert_eq!(
        expand(vec![int_ty, vararg], true, 3, None),
        vec![Some(int_ty), Some(elem), Some(elem)]
    );

    // At equal arity the last argument meets the array when it applies by
    // fixed arity and the element when only by variable arity (JLS
    // 15.12.2.4), and neither while its type doesn't decide.
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, Some(false)),
        vec![Some(int_ty), Some(vararg)]
    );
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, Some(true)),
        vec![Some(int_ty), Some(elem)]
    );
    assert_eq!(
        expand(vec![int_ty, vararg], true, 2, None),
        vec![Some(int_ty), None]
    );
    // A fixed-arity method is never expanded.
    assert_eq!(
        expand(vec![int_ty, vararg], false, 3, Some(true)),
        vec![Some(int_ty), Some(vararg)]
    );
}

// JLS 6.3.2.2: `if (!(o instanceof Exception e)) { }` introduces nothing
// after it, because its then branch completes normally, so the `e` the
// `throw` and the assignment name is the field. A walk that reads the scope
// tree itself, as the precise-rethrow check and the loop's assignment
// collection do, must read the tree name resolution does.
#[test]
fn java_scope_walk_skips_a_pattern_variable_the_if_does_not_introduce() {
    let (mut db, sf) = TestDb::single_java(
        "class C {
            void m(Object o) throws Exception {
                if (!(o instanceof Exception e)) { }
                while (o != null) { e = null; }
                throw e;
            }
            Exception e;
        }",
    );
    db.seal_workspace();
    let ctx = ctx_for(db.db(), sf);
    let body = &ctx.bwsm.body;
    let names_e = |id: ExprId<'_>| matches!(&body.exprs[id], vlie_hir_queries::Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "e");
    let reads: Vec<ExprId<'_>> = body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            vlie_hir_queries::Expr::Throw(e) | vlie_hir_queries::Expr::Assign { target: e, .. }
                if names_e(*e) =>
            {
                Some(*e)
            }
            _ => None,
        })
        .collect();
    assert_eq!(reads.len(), 2, "the `throw e` and the `e = null`");
    for read in reads {
        assert!(
            crate::infer_compat::refinements::resolve_local(read, body, &ctx.bwsm.scopes).is_some(),
            "the raw scope tree still holds the pattern variable after the `if`"
        );
        assert_eq!(
            ctx.resolve_local(read),
            None,
            "the scopes in force resolve `e` to no local, so to the field"
        );
    }
}

// javac's `Annotate` honors `@jdk.internal.ValueBased` and
// `@jdk.internal.RequiresIdentity` written in source once `jdk.internal` is
// exported to the code (REQ-5308, REQ-5309). The gold verdicts compile with
// `--release`, which javac refuses beside `--add-exports` of a system
// module, so the source marks are tested here; `ct.sym` lacks both
// annotation types, so the qualified names resolve to no type.
#[test]
fn java_source_marks_give_value_based_classes_and_identity_parameters() {
    let (mut db, sf) = TestDb::single_java(
        "@jdk.internal.ValueBased final class Val {}
         class Box<@jdk.internal.RequiresIdentity E> {
           void take(@jdk.internal.RequiresIdentity Object o) {}
           static <@jdk.internal.RequiresIdentity M> void gen() {}
           void f(Val v, Box<Object> b, Object o) {
             b.take(v);
             b.take(o);
             Box.<Val>gen();
             Box.<Object>gen();
             synchronized (v) {}
             synchronized (o) {}
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 1, 2);
    let count = |kind| diags.iter().filter(|k| **k == kind).count();
    assert_eq!(
        count(vlie_diagnostics::DiagnosticKind::ValueBasedWhereIdentityExpected),
        2,
        "the value-based argument and the value-based type argument: {diags:?}"
    );
    assert_eq!(
        count(vlie_diagnostics::DiagnosticKind::SynchronizedOnValueBasedClass),
        1,
        "the lock of the source value-based class: {diags:?}"
    );
    let file = sf.file_id(db.db());
    let box_class = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("", &["Box"]),
    );
    assert!(crate::infer_compat::identity::type_param_requires_identity(
        db.db(),
        vlie_declaration_index::ClassViewKey::POOL,
        box_class,
        0
    ));
}

#[test]
fn bug_1027_java_inference_and_overload_regressions() {
    // 1. Primitive array `double[]` must not satisfy `T[]` overload.
    {
        let (mut db, sf) = TestDb::single_java(
            "class A {
               static void take(double[] xs) {}
               static <T> void take(T[] xs) {}
               void test(double[] d) { take(d); }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 0, 2);
        assert!(
            !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
            "double[] must not match T[]: {diags:?}"
        );
    }

    // 2. Nested Error in parameterized formal must not vacuously match unrelated outer class.
    {
        let (mut db, sf) = TestDb::single_java(
            "interface Cmp<T> {}
             interface MyMap<K, V> {}
             class Box<K, V> {
               Box(Cmp<? super K> c) {}
               Box(MyMap<? extends K, ? extends V> m) {}
               static <T> Cmp<T> natural() { return null; }
               void test() {
                 new Box<String, MissingType>(natural());
               }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 2, 3);
        assert!(
            !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
            "MyMap<K, MissingType> must not vacuously accept Cmp: {diags:?}"
        );
    }

    // 3. Exact `void` method ref must not match value-returning functional interface.
    {
        let (mut db, sf) = TestDb::single_java(
            "interface R { void run(); }
             interface C<T> { T call(); }
             class A {
               void work() {}
               void submit(R r) {}
               <T> void submit(C<T> c) {}
               void test(A a) { submit(a::work); }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 2, 3);
        assert!(
            !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
            "exact void method ref must not be value-compatible with C<T>: {diags:?}"
        );
    }

    // 4. Bound method ref `expr::foo` must exclude `static` overloads (JLS §15.13.1).
    {
        let (mut db, sf) = TestDb::single_java(
            "interface F1 { void accept(String s); }
             interface F2 { void accept(String a, String b); }
             class Svc {
               void handle(String s) {}
               static void handle(String a, String b) {}
               static void reg(F1 f) {}
               static void reg(F2 f) {}
               void test(Svc s) { reg(s::handle); }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 2, 4);
        assert!(
            !diags.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
            "bound method ref must ignore static overload: {diags:?}"
        );
    }

    // 5. Method ref receiver must clear enclosing functional-interface target type.
    {
        let (mut db, sf) = TestDb::single_java(
            "interface Consumer<T> { void accept(T t); }
             class Bar {}
             class Series {
               void addBar(Bar b) {}
               static <T> T nonNull(T x) { return x; }
               void use(Consumer<Bar> c) {}
               void test(Series s) { use(nonNull(s)::addBar); }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 2, 3);
        assert!(
            diags.is_empty(),
            "method ref receiver must not inherit Consumer<Bar> target: {diags:?}"
        );
    }

    // 6. Anonymous class overriding superclass method must win overrides().
    {
        let (mut db, sf) = TestDb::single_java(
            "class Base {
               void visit(String s) {}
             }
             class Test {
               void test() {
                 new Base() {
                   void visit(String s) {}
                   void run() { visit(\"x\"); }
                 };
               }
             }",
        );
        db.seal_workspace();
        let mut all = Vec::new();
        for func in vlie_hir_queries::file_functions(db.db(), sf).iter() {
            all.extend(
                crate::infer_compat::inference(db.db(), *func)
                    .diagnostics
                    .iter()
                    .map(|d| d.kind),
            );
        }
        assert!(
            !all.contains(&vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation),
            "anonymous class override must beat superclass method: {all:?}"
        );
    }

    // 7. JLS §15.25.3: `cond ? longVal : null` must box primitive `long` to `java.lang.Long`.
    {
        let (mut db, sf) = TestDb::single_java(
            "class A {
               Long f(boolean b, long x) {
                 return b ? x : null;
               }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db.db(), func);
        let result = crate::infer_compat::inference(db.db(), func);
        let cond_ty = bwsm
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::If { .. }))
            .and_then(|(id, _)| result.expr_types.get(id))
            .expect("conditional expression should have a type");
        assert!(
            !matches!(cond_ty.kind(db.db()), TypeKind::Primitive(_)),
            "cond ? long : null must box to java.lang.Long, got {:?}",
            cond_ty.kind(db.db())
        );
    }

    // 8. EnumConstant resolved through `lookup_field_in_type` on typed receiver.
    {
        let (mut db, sf) = TestDb::single_java(
            "enum Mode { FAST, SAFE }
             class A {
               Mode test(Mode m) { return m.FAST; }
             }",
        );
        db.seal_workspace();
        let diags = infer_diagnostics_at(db.db(), sf, 1, 0);
        assert!(
            !diags.contains(&vlie_diagnostics::DiagnosticKind::UnresolvedField),
            "enum constant must be found in lookup_field_in_type: {diags:?}"
        );
    }
}

#[test]
fn java_nested_conditions_and_lambdas_take_back_their_own_frames() {
    // Each `if`, `&&` and inline lambda saves a frame that its post step
    // takes back; nesting them checks the pairing that `take_continuation` and
    // `post_lambda` assert in a debug build. `t` and `u` are typed only if
    // each condition's narrowing reaches its own branch. The test database
    // has no JDK, so the narrowed type is the file's own `Text`.
    let (mut db, sf) = TestDb::single_java(
        "class N {
           interface F { Object apply(Object o); }
           Object run(Object a, Object b) {
             if (a instanceof Text s && (b instanceof Text t && t.length() > s.length())) {
               if (s.isEmpty()) { return t.trim(); }
             }
             F f = x -> {
               F g = y -> y instanceof Text u && u.isEmpty() ? u.trim() : x;
               return g.apply(x);
             };
             return f.apply(a);
           }
           static class Text {
             int length() { return 0; }
             boolean isEmpty() { return true; }
             Text trim() { return this; }
           }
         }",
    );
    db.seal_workspace();
    let diags = infer_diagnostics_at(db.db(), sf, 0, 1);
    assert!(
        diags.is_empty(),
        "nested conditions and lambdas type every narrowed read: {diags:?}"
    );
}

#[test]
fn java_qualified_type_whose_lexical_head_lacks_the_member_stays_unresolved() {
    // `Mid.A` shadows `Top.A` (JLS 6.4.1), so `A.B` inside `Mid` names a
    // `B` that `Mid.A` lacks: javac reports "cannot find symbol: class B,
    // location: class A". It must not fall through to `Top.A.B`.
    let (mut db, sf) = TestDb::single_java(
        "class Top {
           static class A { static class B {} }
           static class Mid {
             static class A {}
             Object read(A.B b) { return b; }
           }
         }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0).nested(1),
        1,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let result = crate::infer_compat::inference(db.db(), func);
    let param_ty = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::Path(_)))
        .and_then(|(id, _)| result.expr_types.get(id))
        .expect("the parameter read has a type");
    assert!(
        matches!(param_ty.kind(db.db()), TypeKind::Error),
        "`A.B` under the shadowing `Mid.A` must stay unresolved, got {:?}",
        param_ty.kind(db.db())
    );
}

#[test]
fn java_generic_constructor_type_parameter_is_rigid_in_its_body() {
    // A constructor's `T` is owned by `<init>` at its position, as its
    // declaration names it, not by the class's simple name, so the body
    // reads it as the rigid variable the parameter `t` has.
    let (mut db, sf) = TestDb::single_java(
        "class Foo {
           <T> Foo(T t) { T copy = t; }
         }",
    );
    db.seal_workspace();
    let ctx = ctx_for_member(db.db(), sf, 0, 0);
    let (_, declared_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db.db(), ctx.func)
            .expect("the constructor declares type parameters");
    assert!(
        crate::infer_compat::walk::resolve::rigid_type_param_owners(&ctx).contains(&declared_owner),
        "the constructor's own type parameters must be rigid in its body"
    );
    let class = TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        FqName::from_segments("", &["Foo"]),
    );
    assert!(
        crate::infer_compat::walk::resolve::rigid_type_param_owners(&ctx).contains(&class),
        "the enclosing class's type parameters must be rigid too"
    );
}

/// The leaves `result_leaves` gives for the first two-branch `if` of `ctx`'s
/// body once its branches are typed `int` and `long`.
fn numeric_if_leaves(ctx: &mut InferenceContext<'_>) -> usize {
    let db = ctx.db;
    let (conditional, then_branch, else_branch) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            vlie_hir_queries::Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => Some((id, *then_branch, *else_branch)),
            _ => None,
        })
        .expect("the body has a two-branch conditional");
    let primitive =
        |p| InferTy::Resolved(Type::new(db, TypeKind::Primitive(p), Nullability::NotNull));
    ctx.in_progress
        .record_expr(then_branch, primitive(vlie_type_model::PrimitiveType::Int));
    ctx.in_progress
        .record_expr(else_branch, primitive(vlie_type_model::PrimitiveType::Long));
    crate::infer_compat::walk::overload::result_leaves(ctx, conditional).len()
}

#[test]
fn a_numeric_conditional_is_one_result_in_java_and_two_in_kotlin() {
    // JLS 15.25.2 makes `c ? 1 : 2L` a standalone numeric conditional, one
    // result typed by promotion; a Kotlin `if` promotes nothing, so each of
    // its branches is a result of its own.
    let (mut db, sf) =
        TestDb::single_java("class A { void f(boolean c) { long x = c ? 1 : 2L; } }");
    db.seal_workspace();
    let mut ctx = ctx_for(db.db(), sf);
    assert_eq!(numeric_if_leaves(&mut ctx), 1);
    let (mut db, sf) = TestDb::single_kotlin("fun f(c: Boolean) { val x = if (c) 1 else 2L }");
    db.seal_workspace();
    let mut ctx = ctx_for(db.db(), sf);
    assert_eq!(numeric_if_leaves(&mut ctx), 2);
}

#[test]
fn java_inherited_abstract_methods_report_a_bad_argument_once() {
    // `GetBuilder` inherits `build(Name)` from `Builder` and, returning the
    // more specific `GetResponse`, from `Sdk<GetResponse>`: the walk looks
    // the call up in each, and the call keeps one lookup's diagnostics, as
    // javac reports one `cant.apply.symbols`. The test database has no JDK,
    // so the parameter's type is the file's own `Name`.
    let (mut db, sf) = TestDb::single_java(
        "interface Response {}
         interface GetResponse extends Response {}
         interface Builder { Response build(Name name); }
         interface Sdk<T> { T build(Name name); }
         interface GetBuilder extends Builder, Sdk<GetResponse> {}
         class Use {
             GetResponse run(GetBuilder b) { return b.build(1); }
             GetResponse ok(GetBuilder b) { return b.build(new Name()); }
         }
         class Name {}",
    );
    db.seal_workspace();
    let bad = infer_diagnostics_at(db.db(), sf, 5, 0);
    assert!(!bad.is_empty(), "`build(1)` is reported");
    for (i, kind) in bad.iter().enumerate() {
        assert!(
            !bad[i + 1..].contains(kind),
            "{kind:?} is reported more than once: {bad:?}"
        );
    }
    assert!(
        infer_diagnostics_at(db.db(), sf, 5, 1).is_empty(),
        "`build(new Name())` selects `Sdk`'s `build` and reports nothing"
    );
}

#[test]
fn kotlin_script_reads_types_in_kotlin_spelling() {
    use vlie_salsa::{DeclOrigin, FqName, TypeId};
    use vlie_type_model::{Nullability, Type, TypeKind};

    // A `.kts` body is Kotlin: a mapped JVM class reads by its Kotlin name and
    // a platform type keeps its `!` suffix.
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang("fun f() {}", vlie_core::Language::KotlinScript);
    db.seal_workspace();
    let pr = ctx_for_member(db.db(), sf, 0, 0).type_printer();
    let class = |package: &str, name: &str, nullability| {
        let base = TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments(package, &[name]),
        );
        Type::new(
            db.db(),
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            nullability,
        )
    };
    assert_eq!(
        pr.display_type(class("java.lang", "Object", Nullability::NotNull)),
        "Any"
    );
    assert_eq!(
        pr.display_type(class("app", "Box", Nullability::Unknown)),
        "Box!"
    );
}

/// A delegate that has no `getValue` of its own, with no standard library to
/// supply an extension of the name, reports the missing-function code of its
/// scope: the local one for a function-body property, the class-level one for
/// a member property. The gold harness always wires the standard library, so
/// no fixture can reach this condition.
#[test]
fn a_delegate_without_get_value_reports_the_missing_function_of_its_scope() {
    let mut db = TestDb::new();
    let (kotlin, _) = db.add_file_at(
        "/w/p/Delegates.kt",
        "package p
         object Broken
         fun local() {
             val x by Broken
         }
         class Holder {
             val y by Broken
         }",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let mut kinds: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), kotlin)
        .iter()
        .map(|d| d.kind)
        .collect();
    kinds.sort_by_key(|k| k.code());
    assert_eq!(
        kinds,
        [
            vlie_diagnostics::DiagnosticKind::KDelegateOperatorMissing,
            vlie_diagnostics::DiagnosticKind::KDelegatedPropertyMemberOperatorMissing,
        ]
    );
}

/// A string template in a `.kts` script types as `kotlin.String`, as in a
/// `.kt` file, not as `java.lang.String`.
#[test]
fn kotlin_script_string_template_types_as_kotlin_string() {
    for (path, language) in [
        ("/w/p/T.kt", vlie_salsa::Language::Kotlin),
        ("/w/p/T.kts", vlie_salsa::Language::KotlinScript),
    ] {
        let mut db = TestDb::new();
        let (sf, _) = db.add_file_at(path, "fun f() { val s = \"a${1}\" }", language);
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db.db(), func);
        let result = crate::infer_compat::inference(db.db(), func);
        let ty = bwsm
            .body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, vlie_hir_queries::Expr::StringConcat(_)))
            .and_then(|(id, _)| result.expr_types.get(id))
            .expect("the template has a recorded type");
        let TypeKind::Applied { base, .. } = ty.kind(db.db()) else {
            panic!("{path}: template is not a class type");
        };
        assert_eq!(base.fqn(db.db()).display(), "kotlin.String", "{path}");
    }
}

/// Kotlin `require(cond)` and `check(cond)` apply the condition's positive
/// narrowings after the call from `kotlin-stdlib` metadata contracts, unless a
/// user-defined function shadows them.
#[test]
fn kotlin_require_and_check_boolean_contracts_narrow_unless_shadowed() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])].as_slice());

    let mut db = TestDb::new();
    let (sf, _) = db.add_file_at(
        "/w/p/Precond.kt",
        "open class Base
         class Sub : Base() {
             fun only(): Int = 1
         }
         fun narrowed(b: Base, s: String?): Int {
             require(b is Sub)
             check(s != null)
             val n = b.only()
             val len = s.length
             return n + len
         }",
        vlie_salsa::Language::Kotlin,
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars.clone());
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "check(s != null) should narrow s to non-null: {diags:?}"
    );
    assert!(
        !diags.iter().any(|d| {
            d.kind == vlie_diagnostics::DiagnosticKind::KUnresolvedReference
                && d.message().contains("'only'")
        }),
        "require(b is Sub) should narrow b so b.only() resolves: {diags:?}"
    );

    let mut shadowed_db = TestDb::new();
    let (shadowed, _) = shadowed_db.add_file_at(
        "/w/p/Shadowed.kt",
        "fun check(cond: Boolean) {}
         fun f(s: String?): Int {
             check(s != null)
             return s.length
         }",
        vlie_salsa::Language::Kotlin,
    );
    let classpath = vlie_salsa::ClasspathInput::new(shadowed_db.db(), jars);
    shadowed_db.db_mut().set_classpath(classpath);
    shadowed_db.seal_workspace();
    let shadowed_diags: Vec<_> = crate::infer_compat::type_diagnostics(shadowed_db.db(), shadowed)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(
        shadowed_diags.contains(&vlie_diagnostics::DiagnosticKind::KUnsafeCall),
        "user-defined check(Boolean) must not narrow continuation: {shadowed_diags:?}"
    );
}

/// Source `reified` type parameters are read by `vlie_hir_queries::class_type_params`
/// and wired into `InferenceSession::mark_reified` by `walk::solve::solve`, so
/// a `reified` variable fixes ahead of an earlier non-reified variable with
/// lower bounds; bytecode `reified` parameters from `kotlin-stdlib` metadata
/// carry `is_reified` through `BytecodeMethodTypeParamsDecl::type_params`.
#[test]
fn reified_type_parameters_are_wired_from_source_and_bytecode_into_solver() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin(
        "open class Animal
         class Dog : Animal()
         inline fun <T, reified R : T> pick(t: T): R = TODO()
         fun caller() {}",
    );
    db.seal_workspace();
    let ctx = ctx_for_member(db.db(), sf, 3, 0);
    let owner = vlie_declaration_index::source_method_type_param_owner(
        db.db(),
        file_id,
        &vlie_declaration_types::ItemLoc::top_level(2),
        0,
        "pick",
    );
    let tps = vlie_hir_queries::class_type_params(db.db(), ctx.view, owner);
    assert_eq!(
        tps.iter().map(|tp| tp.is_reified).collect::<Vec<_>>(),
        vec![false, true]
    );
    let lookup = |name: &str| {
        let base = vlie_declaration_index::workspace_type_index(db.db())
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture");
        Type::new(
            db.db(),
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let animal = lookup("Animal");
    let dog = lookup("Dog");
    let tp0 = Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let tp1 = Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::NotNull,
    );
    // `T` has lower bound `Dog`, `R` (`reified`) has declared bound `R : T` and
    // expected-type upper bound `Animal`. Because `R` is wired as `reified`,
    // `R` fixes first to `Animal`, pushing `Animal <: T` so `T` resolves to
    // `Animal` (without `mark_reified`, `T` would fix first to `Dog`).
    let sol = crate::infer_compat::walk::solve::solve(
        &ctx,
        &crate::infer_compat::walk::solve::Problem {
            call: None,
            owner,
            declared_bounds: vec![vec![], vec![tp0]],
            pairs: vec![(tp0, dog)],
            return_target: Some((tp1, animal)),
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer_compat::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert_eq!(sol.types, vec![Some(animal), Some(animal)]);
    assert_eq!(sol.informed, vec![true, true]);

    // Bytecode `reified` wiring from `kotlin-stdlib` (`filterIsInstanceTo` has
    // `<reified R, C : MutableCollection<in R>>`).
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut std_db = TestDb::new();
    let (_, kt_file) = std_db.add_kotlin("fun f() {}");
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(std_db.db(), jars);
    std_db.db_mut().set_classpath(classpath);
    std_db.seal_workspace();
    let sdb = std_db.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(sdb, kt_file);
    let facade = vlie_declaration_index::classpath_type_id(
        sdb,
        "kotlin.collections",
        "CollectionsKt___CollectionsKt",
    )
    .expect("kotlin-stdlib declares CollectionsKt___CollectionsKt");
    let decl = vlie_declaration_index::type_decl_in(sdb, view, facade);
    let member_index = decl
        .members(sdb)
        .iter()
        .enumerate()
        .find_map(|(i, m)| {
            (m.name.as_str() == "filterIsInstanceTo"
                && decl
                    .kotlin_type_parameters(i as u32)
                    .is_some_and(|p| p.len() == 2 && p[0].is_reified && !p[1].is_reified))
            .then_some(i as u32)
        })
        .expect("CollectionsKt declares filterIsInstanceTo with <reified R, C>");
    let bc_owner = vlie_hir_queries::method_type_param_owner(sdb, kt_file, facade, member_index)
        .expect("CollectionsKt filterIsInstanceTo has a bytecode method owner");
    let bc_tps = vlie_hir_queries::class_type_params(sdb, view, bc_owner);
    assert_eq!(
        bc_tps.iter().map(|tp| tp.is_reified).collect::<Vec<_>>(),
        vec![true, false],
        "BytecodeMethodTypeParamsDecl must propagate Kotlin metadata reified flags"
    );
}

/// Bounds derived via `pair_source` (`IncorporatedFromDeclaredBound`) and via
/// `fix` rewriting a declared bound from an informed variable mark the target
/// variable `informed`, while pure declared-bound chains stay uninformed.
#[test]
fn derived_declared_bounds_and_informed_fix_mark_kotlin_variables_informed() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin(
        "class Foo
         class Box<T>(var value: T)
         fun <A, B : Box<A>> fromBox(b: B) {}
         fun <T, U : T> after(t: T): U = TODO()
         fun <T : Foo, U : T> pick(): U = TODO()
         fun caller() {}",
    );
    db.seal_workspace();
    let ctx = ctx_for_member(db.db(), sf, 5, 0);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db.db())
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let foo = Type::new(
        db.db(),
        TypeKind::Applied {
            base: lookup("Foo"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let box_of = |arg| {
        Type::new(
            db.db(),
            TypeKind::Applied {
                base: lookup("Box"),
                args: Box::new([TypeArg::Invariant(arg)]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let owner_of = |item: u32, name: &str| {
        vlie_declaration_index::source_method_type_param_owner(
            db.db(),
            file_id,
            &vlie_declaration_types::ItemLoc::top_level(item),
            0,
            name,
        )
    };
    let tp = |owner, index| {
        Type::new(
            db.db(),
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };

    // `B : Box<A>` with `b: Box<Foo>` informs `A` via `IncorporatedFromDeclaredBound`.
    let o1 = owner_of(2, "fromBox");
    let sol = crate::infer_compat::walk::solve::solve(
        &ctx,
        &crate::infer_compat::walk::solve::Problem {
            call: None,
            owner: o1,
            declared_bounds: vec![vec![], vec![box_of(tp(o1, 0))]],
            pairs: vec![(tp(o1, 1), box_of(foo))],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer_compat::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert_eq!(sol.informed, vec![true, true]);
    assert_eq!(sol.types, vec![Some(foo), Some(box_of(foo))]);

    // `U : T` with `t: Foo` informs `U` when `fix(T, Foo)` rewrites `U : T`.
    let o2 = owner_of(3, "after");
    let sol = crate::infer_compat::walk::solve::solve(
        &ctx,
        &crate::infer_compat::walk::solve::Problem {
            call: None,
            owner: o2,
            declared_bounds: vec![vec![], vec![tp(o2, 0)]],
            pairs: vec![(tp(o2, 0), foo)],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer_compat::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert_eq!(sol.informed, vec![true, true]);
    assert_eq!(sol.types, vec![Some(foo), Some(foo)]);

    // Pure declared chain `T : Foo, U : T` with no call-site info stays uninformed.
    let o3 = owner_of(4, "pick");
    let sol = crate::infer_compat::walk::solve::solve(
        &ctx,
        &crate::infer_compat::walk::solve::Problem {
            call: None,
            owner: o3,
            declared_bounds: vec![vec![foo], vec![tp(o3, 0)]],
            pairs: Vec::new(),
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer_compat::infer::CompletionMode::Full,
            exceptions: Default::default(),
        },
    );
    assert_eq!(sol.informed, vec![false, false]);
}

/// Handling an unsettled `Solution` through generic call resolution returns an
/// unresolved (`Error`) result, leaves `method_type_args` empty, and emits
/// `K90001` (`KInternalError`) once at the invocation range.
#[test]
fn kotlin_unsettled_inference_reports_k_internal_error_once() {
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_kotlin("fun <T> id(x: T): T = x\nfun f() { id(1) }");
    db.seal_workspace();
    let mut ctx = ctx_for_member(db.db(), sf, 1, 0);
    let call_expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("body contains id(1) call");
    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        db.db(),
        file_id,
        &vlie_declaration_types::ItemLoc::top_level(0),
        0,
        "id",
    );
    let ret_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let unsettled = crate::infer_compat::walk::solve::Solution {
        types: vec![None],
        informed: vec![false],
        inconsistent: false,
        violates_declared_bound: false,
        declared_bound_violations: Vec::new(),
        denotable: vec![true],
        mismatched_argument: None,
        unsettled: true,
        nested: Vec::new(),
        pcla_bounds: Vec::new(),
        pcla_substitutions: Vec::new(),
        inputs: vec![None],
        resolutions: vec![None],
        influence: Default::default(),
        target_irreducible: false,
        target_contradicted: false,
        completed_partially: false,
        unchecked_conversion: false,
        nested_unchecked: Vec::new(),
    };

    let first = crate::infer_compat::walk::call::finish_unsettled_generic_call(
        &mut ctx, call_expr, tp_owner, ret_ty, &unsettled,
    );
    let second = crate::infer_compat::walk::call::finish_unsettled_generic_call(
        &mut ctx, call_expr, tp_owner, ret_ty, &unsettled,
    );
    assert!(matches!(
        first,
        Some(InferTy::Resolved(ty)) if matches!(ty.kind(db.db()), TypeKind::Error)
    ));
    assert!(matches!(
        second,
        Some(InferTy::Resolved(ty)) if matches!(ty.kind(db.db()), TypeKind::Error)
    ));
    assert!(
        !ctx.in_progress.method_type_args.contains_key(&call_expr),
        "unsettled invocation must not record method_type_args"
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        vlie_diagnostics::DiagnosticKind::KInternalError
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(call_expr)
    );
}
/// Wide `myListOf(Pair(0, v), ...)` (150 elements) completes cleanly without
/// super-linear blowup or false diagnostics.
#[test]
fn kotlin_nested_partial_calls_scale_wide_pair_list() {
    use std::fmt::Write as _;

    let mut pair_args = String::new();
    for i in 0..150 {
        if i > 0 {
            pair_args.push_str(", ");
        }
        let _ = write!(pair_args, "Pair({i}, v)");
    }
    let src = format!(
        "class Val
         class Pair<out A, out B>(val first: A, val second: B)
         class MyList<out T>
         fun <T> myListOf(vararg xs: T): MyList<T> = MyList()
         fun wide(v: Val) = myListOf({pair_args})"
    );
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(&src);
    db.seal_workspace();
    let kinds: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(kinds.is_empty(), "expected clean inference, got {kinds:?}");
}

/// Deep nested `id(id(...(1)...))` (30 levels) completes cleanly without
/// super-linear blowup or false diagnostics.
#[test]
fn kotlin_nested_partial_calls_scale_deep_id_chain() {
    let mut nested_id = String::from("1");
    for _ in 0..30 {
        nested_id = format!("id({nested_id})");
    }
    let src = format!(
        "fun <T> id(x: T): T = x
         fun deep() = {nested_id}"
    );
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(&src);
    db.seal_workspace();
    let kinds: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert!(kinds.is_empty(), "expected clean inference, got {kinds:?}");
}

#[test]
fn bounded_late_t_charges_enclosing_call() {
    let (mut db, sf) = TestDb::single_java(
        "class List<E> {}
         interface Fn<A, B> { B apply(A a); }
         class C {
           static <V extends List<String>> V bounded(V v) { return v; }
           static <A, T> T lateT(Fn<A, T> f) { return null; }
           void run(List raw) {
             bounded(lateT(x -> raw));
           }
         }",
    );
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        2,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let fim = file_import_map(db.db(), sf);
    let mut ctx = InferenceContext::new(db.db(), func, bwsm, fim);
    crate::infer_compat::walk::entry::walk_body(&mut ctx);
    let summary: Vec<String> = ctx
        .in_progress
        .invocations
        .iter()
        .map(|(&id, inv)| {
            let name = match &ctx.bwsm.body.exprs[id] {
                vlie_hir_queries::Expr::Call { method_name, .. } => method_name.as_str(),
                _ => "?",
            };
            let ty = ctx.in_progress.expr_tys.get(id).map(|t| format!("{t:?}"));
            format!(
                "{name}: unchecked={} (bound={}, args={}, red={}, prop={}) ty={ty:?}",
                inv.is_unchecked(),
                inv.unchecked_bound,
                inv.unchecked_args.len(),
                ctx.unchecked_reduction_invocations.contains(&id),
                ctx.propagated_invocations.contains(&id),
            )
        })
        .collect();
    assert!(
        summary
            .iter()
            .any(|s| s.starts_with("bounded: unchecked=true")),
        "expected bounded to be unchecked, got: {summary:?}, diags={:?}",
        ctx.in_progress.diagnostics
    );
    assert!(
        summary
            .iter()
            .any(|s| s.starts_with("lateT: unchecked=false")),
        "expected lateT to stay clean, got: {summary:?}"
    );
}

#[test]
fn unprojected_nested_capture_preserves_same_key_self_placeholder() {
    let (mut db, sf) =
        TestDb::single_java("interface Box<A, B> {}\ninterface Self<T extends Self<T>> {}");
    db.seal_workspace();
    let db = db.db();
    let file_id = sf.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_id);
    let box_tid =
        vlie_declaration_index::resolve_type_id_from(db, file_id, "", "Box").expect("Box");
    let self_tid =
        vlie_declaration_index::resolve_type_id_from(db, file_id, "", "Self").expect("Self");

    // Both the outer projected capture and the inner unprojected expression
    // capture share the same `(owner, index) = (Self, 0)`.
    let self_ph = Type::capture_self_placeholder(db, self_tid, 0);
    let inner_upper = Type::new(
        db,
        TypeKind::Applied {
            base: self_tid,
            args: Box::new([TypeArg::Invariant(self_ph)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let inner_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: self_tid,
            index: 0,
            upper: inner_upper,
            lower: None,
            site: vlie_type_model::CaptureSite::Expression(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    // Outer projected capture has upper `Box<CAP_SELF, inner_capture>`.
    let outer_upper = Type::new(
        db,
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([
                TypeArg::Invariant(self_ph),
                TypeArg::Invariant(inner_capture),
            ]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let outer_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: self_tid,
            index: 0,
            upper: outer_upper,
            lower: None,
            site: vlie_type_model::CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    let projected =
        crate::infer_compat::walk::resolve::project_invocation_captures(db, view, outer_capture);
    let TypeKind::Applied { base, args, .. } = projected.kind(db) else {
        panic!("expected projected Applied Box, got {projected:?}");
    };
    assert_eq!(*base, box_tid);
    assert_eq!(args.len(), 2);
    assert_eq!(
        args[0],
        TypeArg::Star,
        "outer capture's own self-placeholder must project to `?`"
    );
    assert_eq!(
        args[1],
        TypeArg::Invariant(inner_capture),
        "unprojected inner capture with the same (owner, index) must keep its own self-placeholder"
    );
}

/// An explicit type argument on a Kotlin call excludes non-generic overloads
/// so a generic Java or Kotlin overload with matching type-parameter arity is
/// selected instead of a non-generic sibling.
#[test]
fn kotlin_explicit_type_arg_excludes_non_generic_overload() {
    let mut db = TestDb::new();
    db.add_java("package p; public interface Task<V> { V get(); }");
    db.add_java("package p; public interface Job { void run(); }");
    db.add_java("package p; public interface Producer<V> { V call(); }");
    db.add_java(
        "package p;
         public class Pool {
             public Task<?> submit(Job task) { return null; }
             public <T> Task<T> submit(Producer<T> task) { return null; }
         }",
    );
    let (sf, _) = db.add_kotlin(
        r#"
        package c11
        import p.Pool

        fun take(x: Int): String = ""
        fun <T> take(x: T): T = x

        fun useJava(pool: Pool) = pool.submit<Int> { 1 }.get()
        fun useKotlin() = take<Int>(1)
        fun usePlain() = take(1)
        "#,
    );
    db.seal_workspace();

    let body_ty = |top_level_index: u32| {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(top_level_index),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db.db(), func);
        let result = crate::infer_compat::inference(db.db(), func);
        let root = bwsm.body.body_expr.expect("expression body");
        result
            .expr_types
            .get(root)
            .expect("inferred body expression type")
    };

    // top_level(0) = take(Int), top_level(1) = take<T>(T),
    // top_level(2) = useJava, top_level(3) = useKotlin, top_level(4) = usePlain.
    let java_ty = body_ty(2);
    assert_eq!(
        crate::infer_compat::kotlin_view::primitive_of(db.db(), java_ty),
        Some(vlie_type_model::PrimitiveType::Int),
        "pool.submit<Int> {{ 1 }}.get() must select generic submit(Producer<T>) and infer Int, got {:?}",
        java_ty.kind(db.db())
    );

    let kotlin_ty = body_ty(3);
    assert_eq!(
        crate::infer_compat::kotlin_view::primitive_of(db.db(), kotlin_ty),
        Some(vlie_type_model::PrimitiveType::Int),
        "take<Int>(1) must select generic take<T>(T) and infer Int, got {:?}",
        kotlin_ty.kind(db.db())
    );

    let plain_ty = body_ty(4);
    assert_ne!(
        crate::infer_compat::kotlin_view::primitive_of(db.db(), plain_ty),
        Some(vlie_type_model::PrimitiveType::Int),
        "take(1) without explicit type arguments must still select non-generic take(Int): String, got {:?}",
        plain_ty.kind(db.db())
    );
}

/// An explicit type argument bypasses a non-generic member function so a
/// generic extension at a later tower level is selected, and also skips
/// generic overloads with a different type-parameter arity.
#[test]
fn kotlin_explicit_type_arg_falls_through_member_to_generic_extension_and_checks_arity() {
    let (mut db, sf) = TestDb::single_kotlin(
        r#"
        class Box {
            fun pick(x: Int): String = ""
        }
        fun <T> Box.pick(x: T): T = x

        fun <A, B> multi(x: Int): String = ""
        fun <T> multi(x: T): T = x

        fun useMemberExtension(b: Box) = b.pick<Int>(1)
        fun usePlainMember(b: Box) = b.pick(1)
        fun useArity() = multi<Int>(1)
        "#,
    );
    db.seal_workspace();

    let body_ty = |top_level_index: u32| {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(top_level_index),
            0,
        );
        let bwsm = vlie_hir_queries::function_body(db.db(), func);
        let result = crate::infer_compat::inference(db.db(), func);
        let root = bwsm.body.body_expr.expect("expression body");
        result
            .expr_types
            .get(root)
            .expect("inferred body expression type")
    };

    // top_level(0) = class Box, top_level(1) = Box.pick<T>,
    // top_level(2) = multi<A, B>, top_level(3) = multi<T>,
    // top_level(4) = useMemberExtension, top_level(5) = usePlainMember,
    // top_level(6) = useArity.
    let ext_ty = body_ty(4);
    assert_eq!(
        crate::infer_compat::kotlin_view::primitive_of(db.db(), ext_ty),
        Some(vlie_type_model::PrimitiveType::Int),
        "b.pick<Int>(1) must bypass non-generic member and select Box.pick<T>, got {:?}",
        ext_ty.kind(db.db())
    );

    let plain_ty = body_ty(5);
    assert!(
        plain_ty.is_bare(db.db(), vlie_salsa::WellKnownType::KotlinString),
        "b.pick(1) without explicit type arguments must still select member pick(Int): String, got {:?}",
        plain_ty.kind(db.db())
    );

    let arity_ty = body_ty(6);
    assert_eq!(
        crate::infer_compat::kotlin_view::primitive_of(db.db(), arity_ty),
        Some(vlie_type_model::PrimitiveType::Int),
        "multi<Int>(1) must skip two-parameter multi<A, B> and select multi<T>, got {:?}",
        arity_ty.kind(db.db())
    );
}

#[test]
fn java_method_own_type_parameter_satisfies_declared_bound_in_body() {
    // REQ-2425: inside `<A extends Annotation> A findAnnotation(Cls<A> acls)`,
    // `getAnnotation(acls)` satisfies `A <: Annotation` through the method's
    // location-keyed `MethodTypeParams` owner, while an unbounded `<B>` fails.
    let (mut db, sf) = TestDb::single_java(
        "interface Annotation {}
         class Cls<T> {}
         class Base {
             <A extends Annotation> A getAnnotation(Cls<A> acls) { return null; }
         }
         class PropertyWriter extends Base {
             <A extends Annotation> A findAnnotation(Cls<A> acls) {
                 A ann = getAnnotation(acls);
                 return ann;
             }
             <B> B unguarded(Cls<B> bcls) {
                 return getAnnotation(bcls);
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let find_func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let find_bwsm = vlie_hir_queries::function_body(db_ref, find_func);
    let find_result = crate::infer_compat::inference(db_ref, find_func);
    assert!(
        find_result.diagnostics.is_empty(),
        "bounded `getAnnotation(acls)` must satisfy `A <: Annotation`, got {:?}",
        find_result.diagnostics
    );

    let find_owner = vlie_declaration_index::source_method_type_param_owner(
        db_ref,
        file_id,
        &vlie_declaration_types::ItemLoc::top_level(3),
        0,
        "findAnnotation",
    );
    let get_owner = vlie_declaration_index::source_method_type_param_owner(
        db_ref,
        file_id,
        &vlie_declaration_types::ItemLoc::top_level(2),
        0,
        "getAnnotation",
    );
    assert_ne!(find_owner, get_owner);

    let call_id = find_bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. }
                if method_name.as_str() == "getAnnotation" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("findAnnotation calls getAnnotation");
    let call_ty = find_result
        .expr_types
        .get(call_id)
        .expect("getAnnotation call has an inferred type");
    assert_eq!(
        *call_ty.kind(db_ref),
        TypeKind::TypeParam {
            owner: find_owner,
            index: 0,
        },
        "getAnnotation(acls) must return findAnnotation's rigid A, got {:?}",
        call_ty.kind(db_ref)
    );
    let solved = find_result
        .method_type_args(call_id)
        .expect("getAnnotation call records solved method type arguments");
    assert_eq!(solved.owner, get_owner);
    assert_eq!(
        *solved.args[0].kind(db_ref),
        TypeKind::TypeParam {
            owner: find_owner,
            index: 0,
        }
    );

    // Unbounded `<B>` must fail `B <: Annotation` on the `getAnnotation(bcls)`
    // call with an applicability/bound diagnostic (not an unrelated failure).
    let unguarded_func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(3),
        1,
    );
    let unguarded_bwsm = vlie_hir_queries::function_body(db_ref, unguarded_func);
    let unguarded_result = crate::infer_compat::inference(db_ref, unguarded_func);
    let bad_call_id = unguarded_bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. }
                if method_name.as_str() == "getAnnotation" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("unguarded calls getAnnotation");
    let bad_call_range = unguarded_bwsm.source_map.expr_range_in_body(bad_call_id);
    let bound_diag = unguarded_result.diagnostics.iter().find(|d| {
        matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::InferredTypeViolatesBounds
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
                | vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch
        ) && (bad_call_range.contains_range(d.range) || d.range.contains_range(bad_call_range))
    });
    assert!(
        bound_diag.is_some(),
        "unbounded `getAnnotation(bcls)` must report a bound/applicability error at the call, got {:?}",
        unguarded_result.diagnostics
    );
}

#[test]
fn java_self_recursive_bounded_generic_call_keeps_caller_rigid_type() {
    // REQ-2442: a self-recursive bounded generic call substitutes the callee's
    // placeholder only in callee formals/return/bounds, never in the argument
    // or expected target, so both the argument and the result keep the
    // caller's rigid `T`.
    let (mut db, sf) = TestDb::single_java(
        "interface Bound { int mark(); }
         class Rec {
             <T extends Bound> T wrap(T value, int depth) {
                 if (depth <= 0) {
                     return value;
                 }
                 T next = wrap(value, depth - 1);
                 int m = next.mark();
                 return next;
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db_ref, func);
    let result = crate::infer_compat::inference(db_ref, func);
    assert!(
        result.diagnostics.is_empty(),
        "self-recursive bounded call must be clean, got {:?}",
        result.diagnostics
    );

    let wrap_owner = vlie_declaration_index::source_method_type_param_owner(
        db_ref,
        file_id,
        &vlie_declaration_types::ItemLoc::top_level(1),
        0,
        "wrap",
    );
    assert!(matches!(
        wrap_owner.origin(db_ref),
        DeclOrigin::MethodTypeParams {
            member_index: 0,
            ..
        }
    ));

    let (call_id, arg_id) = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "wrap" => Some((id, args[0])),
            _ => None,
        })
        .expect("wrap calls itself recursively");
    let expected_rigid = TypeKind::TypeParam {
        owner: wrap_owner,
        index: 0,
    };
    assert_eq!(
        *result
            .expr_types
            .get(arg_id)
            .expect("arg type")
            .kind(db_ref),
        expected_rigid,
        "argument `value` must keep the caller's rigid T"
    );
    assert_eq!(
        *result
            .expr_types
            .get(call_id)
            .expect("recursive call type")
            .kind(db_ref),
        expected_rigid,
        "recursive call result must keep the caller's rigid T"
    );
    let solved = result
        .method_type_args(call_id)
        .expect("recursive call records solved method type arguments");
    assert_eq!(solved.owner, wrap_owner);
    assert_eq!(*solved.args[0].kind(db_ref), expected_rigid);

    let mark_call = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "mark" => {
                Some(id)
            }
            _ => None,
        })
        .expect("body calls next.mark()");
    assert_eq!(
        *result
            .expr_types
            .get(mark_call)
            .expect("mark call type")
            .kind(db_ref),
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int),
        "next.mark() must resolve through T's declared bound Bound"
    );
}

#[test]
fn kotlin_object_expression_generic_methods_share_inner_owner_and_bounds() {
    // REQ-2441: generic methods of a Kotlin object expression—including two
    // same-named overloads separated by a property—get the same
    // `InnerMethodTypeParams` owner in their bodies and at their call sites,
    // with their declared bounds intact.
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base { fun tag(): Int = 1 }
         open class Other { fun code(): Int = 2 }
         fun caller(b: Base, o: Other): Int {
             val obj = object {
                 fun <T : Base> pick(x: T): T {
                     val k = x.tag()
                     return x
                 }
                 val separator: Int = 0
                 fun <T : Other> pick(tag: Int, x: T): T {
                     val c = x.code()
                     return x
                 }
             }
             val r1 = obj.pick(b)
             val r2 = obj.pick(1, o)
             return r1.tag() + r2.code()
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let view = vlie_declaration_index::ClassViewKey::of_file(db_ref, file_id);
    let caller = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let caller_bwsm = vlie_hir_queries::function_body(db_ref, caller);
    let caller_result = crate::infer_compat::inference(db_ref, caller);
    assert!(
        caller_result.diagnostics.is_empty(),
        "calls to Kotlin object-expression generic overloads must be clean, got {:?}",
        caller_result.diagnostics
    );

    let first_method = caller.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Anonymous(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let second_method = caller.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Anonymous(0),
            member: vlie_hir_queries::InnerMember::Method(1),
        },
    );

    let ctx_for_loc = |func| {
        let bwsm = vlie_hir_queries::function_body(db_ref, func);
        let fim = file_import_map(db_ref, sf);
        InferenceContext::new(db_ref, func, bwsm, fim)
    };
    let owner0 =
        crate::infer_compat::walk::resolve::own_type_param_owner(&ctx_for_loc(first_method))
            .expect("first object-expression pick has an owner");
    let owner2 =
        crate::infer_compat::walk::resolve::own_type_param_owner(&ctx_for_loc(second_method))
            .expect("second object-expression pick has an owner");
    assert_ne!(owner0, owner2);
    assert!(
        matches!(
            owner0.origin(db_ref),
            DeclOrigin::InnerMethodTypeParams {
                member_index: 0,
                ..
            }
        ),
        "first pick must live at collector slot 0, got {:?}",
        owner0.origin(db_ref)
    );
    assert!(
        matches!(
            owner2.origin(db_ref),
            DeclOrigin::InnerMethodTypeParams {
                member_index: 2,
                ..
            }
        ),
        "second pick separated by `separator` must live at collector slot 2, got {:?}",
        owner2.origin(db_ref)
    );

    let base_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "Base")[0];
    let other_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "Other")[0];
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(db_ref, view, owner0, 0)
            .as_ref(),
        &[base_tid]
    );
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(db_ref, view, owner2, 0)
            .as_ref(),
        &[other_tid]
    );

    // Both inner bodies type cleanly using their own declared bounds.
    assert!(
        crate::infer_compat::inference(db_ref, first_method)
            .diagnostics
            .is_empty(),
        "first object-expression pick body must be clean"
    );
    assert!(
        crate::infer_compat::inference(db_ref, second_method)
            .diagnostics
            .is_empty(),
        "second object-expression pick body must be clean"
    );

    // Both call sites in `caller` record the exact same `InnerMethodTypeParams`
    // owners and infer concrete return types `Base` and `Other`.
    let pick_calls: Vec<(ExprId<'_>, usize)> = caller_bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "pick" => Some((id, args.len())),
            _ => None,
        })
        .collect();
    assert_eq!(pick_calls.len(), 2);
    for (call_id, arity) in pick_calls {
        let solved = caller_result
            .method_type_args(call_id)
            .expect("object-expression call solves method type arguments");
        let ret_ty = caller_result
            .expr_types
            .get(call_id)
            .expect("call has return type");
        if arity == 1 {
            assert_eq!(solved.owner, owner0);
            assert!(matches!(
                ret_ty.kind(db_ref),
                TypeKind::Applied { base, .. } if *base == base_tid
            ));
        } else {
            assert_eq!(solved.owner, owner2);
            assert!(matches!(
                ret_ty.kind(db_ref),
                TypeKind::Applied { base, .. } if *base == other_tid
            ));
        }
    }
}

#[test]
fn missing_method_declaration_mints_no_error_type_param_owner() {
    let (mut db, sf) = TestDb::single_java(
        "class Empty {
             int field = 0;
             void host() {
                 class Local { int f = 1; void ok() {} }
                 new Local().ok();
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let default_ctor = FunctionLoc::new(
        db_ref,
        file_id,
        Some(vlie_declaration_types::ItemLoc::top_level(0)),
        vlie_salsa::BodyOwner::DefaultConstructor,
        None,
    );
    let ctx_for_loc = |func| {
        let bwsm = vlie_hir_queries::function_body(db_ref, func);
        let fim = file_import_map(db_ref, sf);
        InferenceContext::new(db_ref, func, bwsm, fim)
    };
    let default_ctx = ctx_for_loc(default_ctor);
    assert!(
        crate::infer_compat::walk::resolve::declaring_method_type_param_owner(&default_ctx)
            .is_none()
    );
    assert!(crate::infer_compat::walk::resolve::own_type_param_owner(&default_ctx).is_none());

    // A field body and an out-of-range FunctionLoc member slot also return None.
    let field_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    assert!(
        crate::infer_compat::walk::resolve::declaring_method_type_param_owner(&ctx_for_loc(
            field_loc
        ))
        .is_none()
    );
    let stale_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        99,
    );
    assert!(
        crate::infer_compat::walk::resolve::declaring_method_type_param_owner(&ctx_for_loc(
            stale_loc
        ))
        .is_none()
    );

    // Local/anonymous class validation via HIR rejects fields and out-of-range slots.
    let host_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        1,
    );
    let host_body = &vlie_hir_queries::function_body(db_ref, host_loc).body;
    let local_tid = vlie_hir_queries::local_class_type_id(db_ref, host_body, host_loc, 0)
        .expect("host declares Local");
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 0).is_none());
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 99).is_none());
    assert!(vlie_hir_queries::method_type_param_owner(db_ref, file_id, local_tid, 1).is_some());
}

#[test]
fn kotlin_generic_extension_property_and_top_level_inner_class_share_canonical_owners() {
    // Siblings covered by the same owner mechanism:
    // 1. A top-level generic Kotlin function exposes its `MethodTypeParams`
    //    owner through `function_type_params` so an inner object reads `T`
    //    and its bound `Base`.
    // 2. A generic extension property (both top-level and inside a Kotlin
    //    object expression) carries a location-keyed owner whose bounds are
    //    readable in its accessor body.
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base { fun tag(): Int = 1 }
         fun <T : Base> make(x: T): Int {
             val obj = object {
                 fun read(): Int = x.tag()
                 val <U : Base> U.label: Int
                     get() = this.tag()
             }
             return obj.read()
         }
         val <V : Base> V.topLabel: Int
             get() = this.tag()",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let view = vlie_declaration_index::ClassViewKey::of_file(db_ref, file_id);
    let base_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "Base")[0];

    // Sibling 1: top-level generic function via `function_type_params`.
    let make_func = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let (params, make_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db_ref, make_func)
            .expect("top-level generic Kotlin function exposes its type parameters");
    assert_eq!(params.len(), 1);
    assert_eq!(
        make_owner,
        vlie_declaration_index::source_method_type_param_owner(
            db_ref,
            file_id,
            &vlie_declaration_types::ItemLoc::top_level(1),
            0,
            "make",
        )
    );
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(db_ref, view, make_owner, 0)
            .as_ref(),
        &[base_tid]
    );

    // Sibling 2a: top-level generic extension property getter.
    let top_prop_getter = FunctionLoc::accessor(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
        false,
    );
    let (_, top_prop_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db_ref, top_prop_getter)
            .expect("top-level generic property exposes its type parameters");
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(
            db_ref,
            view,
            top_prop_owner,
            0
        )
        .as_ref(),
        &[base_tid]
    );
    assert!(
        crate::infer_compat::inference(db_ref, top_prop_getter)
            .diagnostics
            .is_empty(),
        "top-level generic extension property getter must read `this.tag()` cleanly"
    );

    // Sibling 2b: object-expression generic extension property getter.
    let inner_prop_getter = make_func.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Anonymous(0),
            member: vlie_hir_queries::InnerMember::Accessor {
                property: 0,
                setter: false,
            },
        },
    );
    let (_, inner_prop_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db_ref, inner_prop_getter)
            .expect("object-expression generic property exposes its InnerMethodTypeParams owner");
    assert!(matches!(
        inner_prop_owner.origin(db_ref),
        DeclOrigin::InnerMethodTypeParams {
            member_index: 1,
            ..
        }
    ));
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(
            db_ref,
            view,
            inner_prop_owner,
            0
        )
        .as_ref(),
        &[base_tid]
    );
    assert!(
        crate::infer_compat::inference(db_ref, inner_prop_getter)
            .diagnostics
            .is_empty(),
        "object-expression generic extension property getter must read `this.tag()` cleanly"
    );
}

#[test]
fn java_inner_class_type_parameter_shadows_enclosing_class_in_non_generic_method() {
    // JLS 6.4.1: inside `Outer<T extends A>`, `Local<T extends B>`'s non-generic
    // method `T id(T t)` binds `T` to `Local`'s type variable (bounded by `B`),
    // never `Outer`'s (bounded by `A`).
    let (mut db, sf) = TestDb::single_java(
        "class A { int a() { return 1; } }
         class B { int b() { return 2; } }
         class Outer<T extends A> {
             void f() {
                 class Local<T extends B> {
                     T id(T t) {
                         int x = t.b();
                         return t;
                     }
                 }
                 Local<B> l = new Local<B>();
                 B r = l.id(new B());
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let view = vlie_declaration_index::ClassViewKey::of_file(db_ref, file_id);
    let a_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "A")[0];
    let b_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "B")[0];
    let outer_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "Outer")[0];

    let f_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let f_body = &vlie_hir_queries::function_body(db_ref, f_loc).body;
    let local_tid =
        vlie_hir_queries::local_class_type_id(db_ref, f_body, f_loc, 0).expect("f declares Local");
    assert_ne!(local_tid, outer_tid);
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(db_ref, view, outer_tid, 0)
            .as_ref(),
        &[a_tid]
    );
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(db_ref, view, local_tid, 0)
            .as_ref(),
        &[b_tid]
    );

    let id_loc = f_loc.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let id_bwsm = vlie_hir_queries::function_body(db_ref, id_loc);
    let id_res = crate::infer_compat::inference(db_ref, id_loc);
    assert!(
        id_res.diagnostics.is_empty(),
        "Local.id must resolve T to Local's T bounded by B, got {:?}",
        id_res.diagnostics
    );
    let param_binding = match &id_bwsm.body.pats[id_bwsm.body.params[0]] {
        vlie_hir_queries::Pat::Bind { binding, .. } => *binding,
        other => panic!("expected bind pat, got {other:?}"),
    };
    let param_ty = *id_res
        .binding_types
        .get(param_binding)
        .expect("param t has a type");
    assert_eq!(
        *param_ty.kind(db_ref),
        TypeKind::TypeParam {
            owner: local_tid,
            index: 0,
        },
        "parameter t must carry Local's T owner, not Outer's"
    );

    let f_res = crate::infer_compat::inference(db_ref, f_loc);
    assert!(
        f_res.diagnostics.is_empty(),
        "caller l.id(new B()) must type cleanly against Local<B>, got {:?}",
        f_res.diagnostics
    );
}

#[test]
fn kotlin_local_class_primary_constructor_property_does_not_collide_with_generic_extension_property()
 {
    // A Kotlin local class with a primary-constructor property `val label: Int`
    // and a body generic extension property `val <T : Base> T.label: T` must
    // map the extension property's getter to the body property slot (carrying
    // bound `Base`), never the constructor property slot (whose bounds are empty).
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base { fun tag(): Int = 1 }
         fun run(b: Base): Int {
             class Local(val label: Int) {
                 val <T : Base> T.label: T
                     get() {
                         val k = this.tag()
                         return this
                     }
                 fun use(x: Base): Base = x.label
             }
             return Local(0).use(b).tag()
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let view = vlie_declaration_index::ClassViewKey::of_file(db_ref, file_id);
    let base_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("", "Base")[0];

    let run_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let getter_loc = run_loc.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Accessor {
                property: 0,
                setter: false,
            },
        },
    );
    let (_, getter_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db_ref, getter_loc)
            .expect("extension property getter exposes its InnerMethodTypeParams owner");
    assert!(
        matches!(
            getter_owner.origin(db_ref),
            DeclOrigin::InnerMethodTypeParams {
                member_index: 2,
                ..
            }
        ),
        "extension property must land at collector slot 2 (past primary ctor and ctor `val label`), got {:?}",
        getter_owner.origin(db_ref)
    );
    assert_eq!(
        crate::infer_compat::declared_bounds::type_param_bound_classes(
            db_ref,
            view,
            getter_owner,
            0
        )
        .as_ref(),
        &[base_tid]
    );
    assert!(
        crate::infer_compat::inference(db_ref, getter_loc)
            .diagnostics
            .is_empty(),
        "extension property getter must read `this.tag()` cleanly"
    );

    let use_loc = run_loc.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    assert!(
        crate::infer_compat::inference(db_ref, use_loc)
            .diagnostics
            .is_empty(),
        "Local.use calling `x.label` must resolve cleanly"
    );
    assert!(
        crate::infer_compat::inference(db_ref, run_loc)
            .diagnostics
            .is_empty(),
        "run must resolve cleanly"
    );
}

#[test]
fn kotlin_jvm_name_and_generic_property_share_canonical_owner_in_java_call() {
    // Kotlin `@JvmName`-renamed generic functions and generic property getters
    // keep the canonical Kotlin declaration name in their `MethodTypeParams`
    // owner across Declared and JVM views, so expression-body return types
    // inferred in Kotlin substitute cleanly at Java call sites.
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "/w/p/Util.kt",
        "package p\n\
         open class Base { fun mark(): Int = 1 }\n\
         @JvmName(\"renamed\") fun <T : Base> id(t: T) = t\n\
         val <T : Base> T.prop: T get() = this\n\
         class Box {\n\
             @JvmName(\"boxRenamed\") fun <T : Base> echo(t: T) = t\n\
             val <T : Base> T.memberProp: T get() = this\n\
         }\n",
        vlie_salsa::Language::Kotlin,
    );
    let (java_sf, java_file) = db.add_file_at(
        "/w/p/Caller.java",
        "package p;\n\
         class Sub extends Base {}\n\
         class Caller {\n\
             int use(Sub s, Box box) {\n\
                 Sub a = UtilKt.renamed(s);\n\
                 Sub b = UtilKt.getProp(s);\n\
                 Sub c = box.boxRenamed(s);\n\
                 Sub d = box.getMemberProp(s);\n\
                 return a.mark() + b.mark() + c.mark() + d.mark();\n\
             }\n\
         }\n",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let db_ref = db.db();
    let sub_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("p", "Sub")[0];
    let use_func = FunctionLoc::of_member(
        db_ref,
        java_file,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let bwsm = vlie_hir_queries::function_body(db_ref, use_func);
    let res = crate::infer_compat::inference(db_ref, use_func);
    assert!(
        res.diagnostics.is_empty(),
        "Java calls to @JvmName Kotlin generic functions and property getters must be clean, got {:?}",
        res.diagnostics
    );

    let expected_owners = [
        (
            "renamed",
            vlie_declaration_index::source_method_type_param_owner(
                db_ref,
                kt_file,
                &vlie_declaration_types::ItemLoc::top_level(1),
                0,
                "id",
            ),
        ),
        (
            "getProp",
            vlie_declaration_index::source_method_type_param_owner(
                db_ref,
                kt_file,
                &vlie_declaration_types::ItemLoc::top_level(2),
                0,
                "prop",
            ),
        ),
        (
            "boxRenamed",
            vlie_declaration_index::source_method_type_param_owner(
                db_ref,
                kt_file,
                &vlie_declaration_types::ItemLoc::top_level(3),
                0,
                "echo",
            ),
        ),
        (
            "getMemberProp",
            vlie_declaration_index::source_method_type_param_owner(
                db_ref,
                kt_file,
                &vlie_declaration_types::ItemLoc::top_level(3),
                1,
                "memberProp",
            ),
        ),
    ];
    for (call_name, expected_owner) in expected_owners {
        let call_id = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir_queries::Expr::Call { method_name, .. }
                    if method_name.as_str() == call_name =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected call to {call_name}"));
        let ret_ty = res.expr_types.get(call_id).expect("call has return type");
        assert!(
            matches!(ret_ty.kind(db_ref), TypeKind::Applied { base, .. } if *base == sub_tid),
            "{call_name} must infer Sub, got {:?}",
            ret_ty.kind(db_ref)
        );
        let solved = res
            .method_type_args(call_id)
            .unwrap_or_else(|| panic!("{call_name} must record solved method type args"));
        assert_eq!(
            solved.owner, expected_owner,
            "{call_name} must use the canonical Kotlin declaration owner"
        );
    }
    let _ = java_sf;
}

#[test]
fn java_local_generic_constructor_and_kotlin_nested_object_in_generic_getter_keep_owners() {
    // 1. Java local-class generic constructor: explicit `T copy = t;` inside
    //    `<T extends Bound> Local(T t)` resolves `T` to the constructor's
    //    `InnerMethodTypeParams` owner and reads `copy.mark()` through `Bound`.
    let (mut db, sf) = TestDb::single_java(
        "interface Bound { int mark(); }
         class Host {
             void f(Bound b) {
                 class Local {
                     <T extends Bound> Local(T t) {
                         T copy = t;
                         int m = copy.mark();
                     }
                 }
                 new Local(b);
             }
         }",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let file_id = sf.file_id(db_ref);
    let f_loc = FunctionLoc::of_member(
        db_ref,
        file_id,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let ctor_loc = f_loc.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let (_, ctor_owner) =
        crate::infer_compat::declared_bounds::function_type_params(db_ref, ctor_loc)
            .expect("local generic constructor has InnerMethodTypeParams owner");
    assert!(matches!(
        ctor_owner.origin(db_ref),
        DeclOrigin::InnerMethodTypeParams {
            member_index: 0,
            ..
        }
    ));
    let ctor_bwsm = vlie_hir_queries::function_body(db_ref, ctor_loc);
    let ctor_res = crate::infer_compat::inference(db_ref, ctor_loc);
    assert!(
        ctor_res.diagnostics.is_empty(),
        "local generic constructor body must be clean, got {:?}",
        ctor_res.diagnostics
    );
    let copy_binding = ctor_bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "copy").then_some(id))
        .expect("body declares local `copy`");
    assert_eq!(
        *ctor_res
            .binding_types
            .get(copy_binding)
            .expect("copy has type")
            .kind(db_ref),
        TypeKind::TypeParam {
            owner: ctor_owner,
            index: 0,
        },
        "explicit `T copy` in local generic constructor must carry the constructor's owner"
    );
    let mark_call = ctor_bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "mark" => {
                Some(id)
            }
            _ => None,
        })
        .expect("body calls copy.mark()");
    assert_eq!(
        *ctor_res
            .expr_types
            .get(mark_call)
            .expect("mark has type")
            .kind(db_ref),
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int)
    );

    // 2. Nested object inside a Kotlin generic extension property getter keeps
    //    the enclosing property's rigid type variable.
    let (mut kt_db, kt_sf) = TestDb::single_kotlin(
        "open class Base { fun tag(): Int = 1 }
         val <T : Base> T.wrap: Int
             get() {
                 val obj = object {
                     fun read(v: T): Int {
                         val copy: T = v
                         return copy.tag()
                     }
                 }
                 return obj.read(this)
             }",
    );
    kt_db.seal_workspace();
    let kdb = kt_db.db();
    let kfile = kt_sf.file_id(kdb);
    let getter_loc = FunctionLoc::accessor(
        kdb,
        kfile,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
        false,
    );
    let (_, prop_owner) =
        crate::infer_compat::declared_bounds::function_type_params(kdb, getter_loc)
            .expect("top-level generic property has MethodTypeParams owner");
    let read_loc = getter_loc.child(
        kdb,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Anonymous(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let read_bwsm = vlie_hir_queries::function_body(kdb, read_loc);
    let read_ctx = InferenceContext::new(
        kdb,
        read_loc,
        read_bwsm.clone(),
        file_import_map(kdb, kt_sf),
    );
    assert!(
        crate::infer_compat::walk::resolve::rigid_type_param_owners(&read_ctx)
            .contains(&prop_owner),
        "nested object inside generic property getter must keep the enclosing property owner rigid"
    );
    let read_res = crate::infer_compat::inference(kdb, read_loc);
    assert!(
        read_res.diagnostics.is_empty(),
        "nested object method reading enclosing generic property T must be clean, got {:?}",
        read_res.diagnostics
    );
    let kt_copy = read_bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "copy").then_some(id))
        .expect("read declares local `copy`");
    assert_eq!(
        *read_res
            .binding_types
            .get(kt_copy)
            .expect("copy has type")
            .kind(kdb),
        TypeKind::TypeParam {
            owner: prop_owner,
            index: 0,
        },
        "explicit `val copy: T` inside nested object must resolve to enclosing property's owner"
    );
}

#[test]
fn kotlin_generic_overloaded_index_get_matches_direct_call_across_files() {
    // Generic overloaded `operator fun get` with same-index receiver (`T`) and
    // method (`R`/`M`) type parameters and cross-file bounds must agree between
    // bracket `box[k]` and direct `box.get(k)` syntax on selected declaration,
    // solved owner, concrete return type, and bound enforcement.
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/b/Bounds.kt",
        "package b\n\
         open class Tag { fun tagId(): Int = 1 }\n\
         class SubTag : Tag()\n\
         open class Other { fun code(): Int = 2 }\n\
         class SubOther : Other()\n\
         class Unrelated\n",
        vlie_salsa::Language::Kotlin,
    );
    let (_, holder_file) = db.add_file_at(
        "/w/h/Holder.kt",
        "package h\n\
         import b.Tag\n\
         import b.Other\n\
         class Pair2<A, B>(val first: A, val second: B)\n\
         class Box<T>(val item: T) {\n\
             operator fun <R : Tag> get(k: R): Pair2<T, R> = Pair2(item, k)\n\
             operator fun <M : Other> get(k: M): M = k\n\
         }\n",
        vlie_salsa::Language::Kotlin,
    );
    let (_, caller_file) = db.add_file_at(
        "/w/c/Caller.kt",
        "package c\n\
         import b.*\n\
         import h.*\n\
         class Key\n\
         fun ok(box: Box<Key>, t: SubTag, o: SubOther): Int {\n\
             val p1 = box[t]\n\
             val p2 = box.get(t)\n\
             val o1 = box[o]\n\
             val o2 = box.get(o)\n\
             return p1.second.tagId() + p2.second.tagId() + o1.code() + o2.code()\n\
         }\n\
         fun badIndex(box: Box<Key>, u: Unrelated) = box[u]\n\
         fun badDirect(box: Box<Key>, u: Unrelated) = box.get(u)\n",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let db_ref = db.db();

    let key_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("c", "Key")[0];
    let sub_tag_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("b", "SubTag")[0];
    let sub_other_tid =
        vlie_declaration_index::workspace_type_index(db_ref).lookup("b", "SubOther")[0];
    let pair2_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("h", "Pair2")[0];
    let box_tid = vlie_declaration_index::workspace_type_index(db_ref).lookup("h", "Box")[0];

    let ok_func = FunctionLoc::of_member(
        db_ref,
        caller_file,
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let ok_bwsm = vlie_hir_queries::function_body(db_ref, ok_func);
    let ok_res = crate::infer_compat::inference(db_ref, ok_func);
    assert!(
        ok_res.diagnostics.is_empty(),
        "valid generic overloaded bracket and direct get calls must be clean, got {:?}",
        ok_res.diagnostics
    );

    let binding_ty = |name: &str| {
        let b = ok_bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
            .unwrap_or_else(|| panic!("binding {name}"));
        *ok_res.binding_types.get(b).expect("binding has type")
    };
    let p1 = binding_ty("p1");
    let p2 = binding_ty("p2");
    assert_eq!(
        p1, p2,
        "bracket `box[t]` and direct `box.get(t)` must infer identical return types"
    );
    let TypeKind::Applied { base, args, .. } = p1.kind(db_ref) else {
        panic!("expected Pair2<Key, SubTag>, got {:?}", p1.kind(db_ref));
    };
    assert_eq!(*base, pair2_tid);
    assert_eq!(args.len(), 2);
    assert!(matches!(
        args[0].inner().expect("arg 0").kind(db_ref),
        TypeKind::Applied { base, .. } if *base == key_tid
    ));
    assert!(matches!(
        args[1].inner().expect("arg 1").kind(db_ref),
        TypeKind::Applied { base, .. } if *base == sub_tag_tid
    ));

    let o1 = binding_ty("o1");
    let o2 = binding_ty("o2");
    assert_eq!(
        o1, o2,
        "bracket `box[o]` and direct `box.get(o)` must infer identical return types"
    );
    assert!(matches!(
        o1.kind(db_ref),
        TypeKind::Applied { base, .. } if *base == sub_other_tid
    ));

    // Verify selected declarations and solved method owners match between
    // `Expr::Index` and `Expr::Call` for both overloads.
    let index_exprs: Vec<ExprId<'_>> = ok_bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, vlie_hir_queries::Expr::Index { .. }).then_some(id))
        .collect();
    let get_calls: Vec<ExprId<'_>> = ok_bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "get" => {
                Some(id)
            }
            _ => None,
        })
        .collect();
    assert_eq!(index_exprs.len(), 2);
    assert_eq!(get_calls.len(), 2);

    let box_decl = vlie_declaration_index::type_decl(db_ref, box_tid);
    let get_slots: Vec<u32> = box_decl
        .members(db_ref)
        .iter()
        .filter(|m| m.name.as_str() == "get")
        .map(|m| m.member_index)
        .collect();
    assert_eq!(get_slots.len(), 2);
    let first_get_owner = vlie_declaration_index::source_method_type_param_owner(
        db_ref,
        holder_file,
        &vlie_declaration_types::ItemLoc::top_level(1),
        get_slots[0],
        "get",
    );
    let second_get_owner = vlie_declaration_index::source_method_type_param_owner(
        db_ref,
        holder_file,
        &vlie_declaration_types::ItemLoc::top_level(1),
        get_slots[1],
        "get",
    );
    assert_ne!(first_get_owner, second_get_owner);

    fn resolved_member<'db>(
        def: Option<&vlie_hir_queries::DefId<'db>>,
    ) -> Option<(TypeId<'db>, u32)> {
        match def.map(|d| d.kind) {
            Some(vlie_hir_queries::DefKind::Function(m)) => Some((m.owner, m.index)),
            _ => None,
        }
    }

    // Pair 0 (`box[t]` vs `box.get(t)` -> first `get`)
    assert_eq!(
        resolved_member(ok_res.call_resolutions.get(index_exprs[0])),
        Some((box_tid, get_slots[0])),
        "bracket `box[t]` must select the first `get` overload"
    );
    assert_eq!(
        resolved_member(ok_res.call_resolutions.get(get_calls[0])),
        Some((box_tid, get_slots[0])),
        "direct `box.get(t)` must select the first `get` overload"
    );
    assert_eq!(
        ok_res.method_type_args(index_exprs[0]).map(|s| s.owner),
        Some(first_get_owner)
    );
    assert_eq!(
        ok_res.method_type_args(get_calls[0]).map(|s| s.owner),
        Some(first_get_owner)
    );

    // Pair 1 (`box[o]` vs `box.get(o)` -> second `get`)
    assert_eq!(
        resolved_member(ok_res.call_resolutions.get(index_exprs[1])),
        Some((box_tid, get_slots[1])),
        "bracket `box[o]` must select the second `get` overload"
    );
    assert_eq!(
        resolved_member(ok_res.call_resolutions.get(get_calls[1])),
        Some((box_tid, get_slots[1])),
        "direct `box.get(o)` must select the second `get` overload"
    );
    assert_eq!(
        ok_res.method_type_args(index_exprs[1]).map(|s| s.owner),
        Some(second_get_owner)
    );
    assert_eq!(
        ok_res.method_type_args(get_calls[1]).map(|s| s.owner),
        Some(second_get_owner)
    );

    // Negative bound check: `Unrelated` satisfies neither `Tag` nor `Other`.
    let bad_index_res = crate::infer_compat::inference(
        db_ref,
        FunctionLoc::of_member(
            db_ref,
            caller_file,
            vlie_declaration_types::ItemLoc::top_level(2),
            0,
        ),
    );
    let bad_direct_res = crate::infer_compat::inference(
        db_ref,
        FunctionLoc::of_member(
            db_ref,
            caller_file,
            vlie_declaration_types::ItemLoc::top_level(3),
            0,
        ),
    );
    assert!(
        !bad_index_res.diagnostics.is_empty(),
        "bracket `box[u]` violating cross-file bounds must report a diagnostic"
    );
    assert!(
        !bad_direct_res.diagnostics.is_empty(),
        "direct `box.get(u)` violating cross-file bounds must report a diagnostic"
    );
}

/// Kotlin star capture preserves intersection nullability (`Nullable` when
/// every bound holds null, `NotNull` when at least one bound is non-null),
/// while Java capture keeps `java.lang.Object` and `NotNull` intersections.
#[test]
fn kotlin_star_capture_preserves_all_nullable_vs_mixed_intersection_nullability() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "interface I1
         interface I2
         class NullableMulti<E> where E : I1?, E : I2?
         class MixedMulti<E> where E : I1?, E : I2
         class OpenBox<E>
         fun anchor() {}",
    );
    let (_, java_file) = db.add_java(
        "interface J1 {}
         interface J2 {}
         class JMulti<E extends J1 & J2> {}
         class JBox<E> {}
         class Host { void anchor() {} }",
    );
    db.seal_workspace();
    let db = db.db();

    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let star_of = |tid| {
        Type::new(
            db,
            TypeKind::Applied {
                base: tid,
                args: Box::new([TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };

    // Kotlin capture context.
    let kt_sf = db.lookup_file(kt_file).expect("kt source file");
    let kt_fn = *vlie_hir_queries::file_functions(db, kt_sf)
        .first()
        .expect("kt anchor");
    let kt_bwsm = vlie_hir_queries::function_body(db, kt_fn);
    let kt_imports = vlie_name_resolution::import_map::file_import_map(db, kt_sf);
    let kt_ctx = InferenceContext::new(db, kt_fn, kt_bwsm, kt_imports);

    let cap_all_null = crate::infer_compat::walk::resolve::capture_kotlin_type(
        &kt_ctx,
        star_of(lookup("NullableMulti")),
        CaptureSite::Argument(0),
    );
    let TypeKind::Applied { args, .. } = cap_all_null.kind(db) else {
        panic!("expected captured Applied");
    };
    let TypeArg::Invariant(cap_var) = args[0] else {
        panic!("expected invariant capture var");
    };
    assert!(
        crate::infer_compat::kotlin_view::holds_null(db, kt_ctx.view, cap_var),
        "all-nullable multi-bound star capture must hold null"
    );
    let any = crate::infer_compat::kotlin_view::builtin(db, kt_ctx.view, "Any");
    let mut kt_chk = crate::infer_compat::subtype_checker::SubtypeChecker::new(db, kt_ctx.view);
    assert!(
        !kt_chk.is_subtype(cap_var, any),
        "all-nullable multi-bound capture must not be subtype of Any"
    );

    let cap_mixed = crate::infer_compat::walk::resolve::capture_kotlin_type(
        &kt_ctx,
        star_of(lookup("MixedMulti")),
        CaptureSite::Argument(1),
    );
    let TypeKind::Applied { args, .. } = cap_mixed.kind(db) else {
        panic!("expected captured Applied");
    };
    let TypeArg::Invariant(cap_mixed_var) = args[0] else {
        panic!("expected invariant capture var");
    };
    assert!(
        !crate::infer_compat::kotlin_view::holds_null(db, kt_ctx.view, cap_mixed_var),
        "mixed nullable/non-null multi-bound star capture must not hold null"
    );
    assert!(
        kt_chk.is_subtype(cap_mixed_var, any),
        "mixed multi-bound capture must satisfy Any"
    );

    // Java capture context preserves JLS §5.1.10 (`Object` default and `NotNull` intersection).
    let java_sf = db.lookup_file(java_file).expect("java source file");
    let java_fn = *vlie_hir_queries::file_functions(db, java_sf)
        .first()
        .expect("java anchor");
    let java_bwsm = vlie_hir_queries::function_body(db, java_fn);
    let java_imports = vlie_name_resolution::import_map::file_import_map(db, java_sf);
    let java_ctx = InferenceContext::new(db, java_fn, java_bwsm, java_imports);

    let cap_jbox = crate::infer_compat::walk::resolve::capture_java_type(
        &java_ctx,
        star_of(lookup("JBox")),
        CaptureSite::Argument(0),
    );
    let TypeKind::Applied { args, .. } = cap_jbox.kind(db) else {
        panic!("expected Java captured Applied");
    };
    let TypeArg::Invariant(jcap) = args[0] else {
        panic!("expected invariant Java capture");
    };
    let TypeKind::Captured { upper, .. } = jcap.kind(db) else {
        panic!("expected Captured");
    };
    assert!(
        upper.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject),
        "Java star capture default upper bound must stay java.lang.Object"
    );
}

/// Two distinct joined Kotlin calls with identical projected classes at
/// argument 0 mint distinct `CaptureSite::JoinedArgument` identities so
/// passing both to an enclosing invariant parameter flags `K10004`, while an
/// unresolved declared bound emits no spurious `K10005`.
#[test]
fn joined_kotlin_invocations_mint_distinct_argument_capture_sites() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class OpenBox<E>(val value: E)
         class PairBox<A, B>(val first: A, val second: B)
         class Tag
         class Rock
         fun <T, R> pairWith(b: OpenBox<T>): PairBox<OpenBox<T>, R> = null!!
         fun <U, V> takePair(x: PairBox<OpenBox<U>, V>, y: PairBox<OpenBox<U>, V>, v: V) {}
         fun <T : MissingBound> unknownBound(x: T) {}
         fun test(ob1: OpenBox<*>, ob2: OpenBox<*>, tag: Tag, r: Rock) {
             takePair(pairWith(ob1), pairWith(ob2), tag)
             unknownBound(r)
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let sf = db.lookup_file(file_id).expect("source file");
    let diags: Vec<_> = vlie_hir_queries::file_functions(db, sf)
        .iter()
        .flat_map(|&f| crate::infer_compat::inference(db, f).diagnostics.clone())
        .collect();
    assert!(
        diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KIncompatibleInferenceBounds),
        "distinct joined calls must not alias their arg-0 captures; got {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KInferredTypeViolatesBounds),
        "unresolved declared bound must not emit K10005; got {diags:?}"
    );
}

/// Kotlin result-type substitution preserves `solved` adjustments (`widen_to_type_variables`,
/// `REQ-2415` unresolved-argument `Error`, and `K10003` fallback) while projecting
/// invocation-local captures on consistent joined calls without leaking captures to `fixup`.
#[test]
fn kotlin_result_type_preserves_widened_error_and_projected_captures() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "open class Animal
         class Box<E>(val value: E)
         class PairBox<A, B>(val first: A, val second: B)
         fun <A> invariant(a: A?): Box<A> = null!!
         fun <T : Animal> wrap(x: T): T = x
         fun <T : Animal> empty(): T = null!!
         fun <T, N> tagged(b: Box<T>, n: N): PairBox<Box<T>, N> = PairBox(b, n)
         fun <U, V> takeOne(x: PairBox<Box<U>, V>, v: V): PairBox<Box<U>, V> = x
         fun <T> checkWidened(t: T): Box<T> {
             val r = invariant(t)
             return r
         }
         fun checkBlind() { val x = wrap(missing) }
         fun checkTargeted(): Animal = wrap(missing)
         fun checkNoInfo() { val x = empty() }
         fun checkJoinedClean(ob: Box<*>): PairBox<*, Long> = takeOne(tagged(ob, 1), 1L)",
    );
    db.seal_workspace();
    let db = db.db();
    let sf = db.lookup_file(file_id).expect("source file");
    let functions = vlie_hir_queries::file_functions(db, sf);

    let find_fn = |name: &str| {
        functions
            .iter()
            .copied()
            .find(|&f| {
                let tree = vlie_item_tree::queries::item_tree(db, sf);
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == name)
            })
            .expect("function exists")
    };

    // 1. `widen_to_type_variables`: `invariant(t)` yields `Box<T>`, not `Box<T & Any>`.
    let widened_fn = find_fn("checkWidened");
    let widened_inf = crate::infer_compat::inference(db, widened_fn);
    let widened_body = &vlie_hir_queries::function_body(db, widened_fn).body;
    let call_expr = widened_body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "invariant")
                .then_some(id)
        })
        .expect("invariant call");
    let call_ty = widened_inf.expr_types.get(call_expr).expect("call typed");
    let TypeKind::Applied { args, .. } = call_ty.kind(db) else {
        panic!("expected Box<T>, got {call_ty:?}");
    };
    assert!(
        matches!(args.first(), Some(TypeArg::Invariant(arg)) if matches!(arg.kind(db), TypeKind::TypeParam { .. })),
        "widened result must keep TypeParam T rather than Intersection T & Any, got {call_ty:?}"
    );

    // 2. `REQ-2415`: an unresolved argument without another source of type
    // information yields `Error`, not the declared bound `Animal`.
    let blind_fn = find_fn("checkBlind");
    let blind_inf = crate::infer_compat::inference(db, blind_fn);
    let blind_body = &vlie_hir_queries::function_body(db, blind_fn).body;
    let wrap_call = blind_body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "wrap")
                .then_some(id)
        })
        .expect("wrap call");
    let wrap_ty = blind_inf.expr_types.get(wrap_call).expect("wrap typed");
    assert!(
        matches!(wrap_ty.kind(db), TypeKind::Error),
        "bounded parameter with unresolved argument must yield Error (REQ-2415), got {wrap_ty:?}"
    );

    // The same unresolved argument under a known target has genuine
    // call-site evidence, so it may resolve from that target.
    let targeted_fn = find_fn("checkTargeted");
    let targeted_inf = crate::infer_compat::inference(db, targeted_fn);
    let targeted_body = &vlie_hir_queries::function_body(db, targeted_fn).body;
    let wrap_call = targeted_body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "wrap")
                .then_some(id)
        })
        .expect("wrap call");
    let wrap_ty = targeted_inf.expr_types.get(wrap_call).expect("wrap typed");
    assert!(matches!(wrap_ty.kind(db), TypeKind::Applied { base, .. }
        if base.fqn(db).class_path.last().map(|name| name.as_str()) == Some("Animal")));

    // 3. K10003 unconstrained bounded parameter yields `Error`, not `Animal`.
    let no_info_fn = find_fn("checkNoInfo");
    let no_info_inf = crate::infer_compat::inference(db, no_info_fn);
    let no_info_body = &vlie_hir_queries::function_body(db, no_info_fn).body;
    let empty_call = no_info_body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "empty")
                .then_some(id)
        })
        .expect("empty call");
    let empty_ty = no_info_inf.expr_types.get(empty_call).expect("empty typed");
    assert!(
        no_info_inf
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter),
        "empty() without expected type must report K10003; got {:?}",
        no_info_inf.diagnostics
    );
    assert!(
        matches!(empty_ty.kind(db), TypeKind::Error),
        "K10003 unconstrained bounded parameter must yield Error, got {empty_ty:?}"
    );

    // 4. Consistent joined capture (`takeOne(tagged(ob, 1))`) completes cleanly
    //    with all recorded types capture-free (no panic in `fixup::ground`).
    let joined_fn = find_fn("checkJoinedClean");
    let joined_inf = crate::infer_compat::inference(db, joined_fn);
    assert!(
        joined_inf.diagnostics.is_empty(),
        "consistent joined capture must emit no diagnostics; got {:?}",
        joined_inf.diagnostics
    );
    for (_, ty) in joined_inf.expr_types.iter() {
        assert!(
            !ty.has_transient_capture(db),
            "no transient capture may survive fixup: {ty:?}"
        );
    }
}

#[test]
fn pcla_synthetic_iterator_joins_body_constraints() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Value { fun length(): Int = 1 }
         class Cursor { operator fun hasNext(): Boolean = false; operator fun next(): Int = 1 }
         operator fun <T> T.iterator(): Cursor = Cursor()
         interface Sink<T> { fun get(): T; fun put(value: T) }
         fun <T> build(block: Sink<T>.() -> Unit): T = TODO()
         fun use() { val result = build { for (item in get()) {}; put(Value()) }; result.length() }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(5),
        0,
    );
    let infer = crate::infer_compat::inference(db.db(), func);
    assert!(infer.diagnostics.is_empty(), "{:?}", infer.diagnostics);
}

/// Tests REQ-6105, REQ-6106: a Java method that overrides a Kotlin function
/// takes that function's parameter names and defaults, and no others.
#[test]
fn java_override_takes_the_kotlin_functions_parameter_names() {
    use vlie_diagnostics::DiagnosticKind::{KNamedArgumentsNotAllowed, KUnknownNamedArgument};

    for (call, expected) in [
        ("Sub().f(b = 1, a = 2)", None),
        ("Sub().f(1)", None),
        ("Deep().f(a = 1, b = 2)", None),
        ("Sub().g(a = 1)", None),
        ("Same().h(p = 1)", None),
        ("Sub().f(x = 1, y = 2)", Some(KUnknownNamedArgument)),
        ("Deep().f(v = 1, w = 2)", Some(KUnknownNamedArgument)),
        ("Sub().own(q = 1)", Some(KNamedArgumentsNotAllowed)),
        // Neither function overrides the other, and their names differ.
        ("Both().h(p = 1)", Some(KNamedArgumentsNotAllowed)),
        ("Both().h(q = 1)", Some(KNamedArgumentsNotAllowed)),
        ("Both().h(1)", None),
    ] {
        let (mut db, sf) = TestDb::single_kotlin(&format!(
            "fun use() {{ {call} }}
             open class Base {{ open fun f(a: Int, b: Int = 1) {{}}; open fun g(a: Int) {{}} }}
             interface One {{ fun h(p: Int) }}
             interface Two {{ fun h(q: Int) }}
             interface Three {{ fun h(p: Int) }}"
        ));
        db.add_java(
            "public class Sub extends Base { public void f(int x, int y) {} \
             public void g(String s) {} public void own(int q) {} }",
        );
        db.add_java("public class Deep extends Sub { public void f(int v, int w) {} }");
        db.add_java("public class Both implements One, Two { public void h(int x) {} }");
        db.add_java("public class Same implements One, Three { public void h(int x) {} }");
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let kinds: Vec<_> = crate::infer_compat::inference(db.db(), func)
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect();
        match expected {
            None => assert!(kinds.is_empty(), "{call}: {kinds:?}"),
            Some(kind) => assert!(kinds.contains(&kind), "{call}: {kinds:?}"),
        }
    }
}
