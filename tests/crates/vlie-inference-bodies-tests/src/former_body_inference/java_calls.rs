// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Matches javac 25 (`Types.isSignaturePolymorphic` + `Resolve.selectBest`):
/// an unannotated `native` `Object...` method on `VarHandle` is signature
/// polymorphic for any argument list, while a non-varargs `native`
/// `Object[]` method still requires an `Object[]` argument yet adapts its
/// return type once selected.
#[test]
fn source_handle_polymorphic_signature_matches_javac_varargs_and_array_rules() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java(
        "package java.lang.invoke;
            public abstract class VarHandle {
                public native Object ordinary(Object... xs);
                public native Object array(Object[] xs);
            }",
    );
    let (use_sf, _) = db.add_java(
        "import java.lang.invoke.VarHandle;
            class Use {
                int okVarargs(VarHandle vh) { return (int) vh.ordinary(1, 2); }
                int okArray(VarHandle vh, Object[] arr) { return (int) vh.array(arr); }
                void okArrayStmt(VarHandle vh, Object[] arr) { vh.array(arr); }
                int badArrayArity(VarHandle vh) { return (int) vh.array(1, 2); }
                int badArrayArg(VarHandle vh) { return (int) vh.array(\"hi\"); }
            }",
    );
    db.seal_workspace();
    let db = db.db();
    let kinds = |member| -> Vec<vlie_diagnostics::DiagnosticKind> {
        inference(db, func_loc_at(db, use_sf, 0, member))
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect()
    };
    assert_eq!(kinds(0), [], "unannotated native Object... is polymorphic");
    assert_eq!(kinds(1), [], "non-varargs native Object[] adapts result");
    assert_eq!(kinds(2), [], "statement context on non-varargs Object[]");
    assert_eq!(
        kinds(3),
        [vlie_diagnostics::DiagnosticKind::InvalidArgumentCount],
        "non-varargs Object[] rejects wrong arity"
    );
    assert_eq!(
        kinds(4),
        [vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch],
        "non-varargs Object[] rejects non-array argument"
    );
}

/// A cyclic hierarchy javac rejects (JLS 8.1.4), a local class extending
/// itself and two member classes of a local class extending each other,
/// still ends the walk that reads an inherited member class's enclosing
/// arguments, which only its record of the classes it visited stops. The
/// member classes then read `In` from the local class around them, an
/// `Out<S>`, so `x.t` is an `S`.
#[test]
fn cyclic_local_hierarchy_ends_the_supertype_walk() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Out<T> { class In { T t; } }
            class L {
                void m() {
                    class P extends P {
                        void r() { In x = new In(); Object o = x.t; }
                    }
                    class H extends Out<S> {
                        class A extends B {
                            void r() { In x = new In(); S s = x.t; U u = x.t; }
                        }
                        class B extends A {}
                    }
                }
            }
            class S {}
            class U {}"#,
    );
    db.seal_workspace();
    // `P` is the body's local class 0, and `A`, after `H`, class 2.
    let method_of = |local_index| {
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_declaration_types::ItemLoc::top_level(1),
            0,
        )
        .child(
            db.db(),
            vlie_hir_queries::InnerStep {
                class: vlie_hir_queries::InnerClass::Local(local_index),
                member: vlie_hir_queries::InnerMember::Method(0),
            },
        );
        inference(db.db(), func)
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>()
    };
    let in_p = method_of(0);
    assert!(in_p.is_empty(), "got {in_p:?}");
    let in_a = method_of(2);
    assert_eq!(
        in_a,
        [vlie_diagnostics::DiagnosticKind::TypeMismatch],
        "only `U u = x.t` is a mismatch"
    );
}

/// A bare Java constructor-delegation call (`this(...)`/`super(...)`)
/// used to lower with a receiver expression and method name `"invoke"`
/// — `lower_call_expr`'s `THIS_KW`/`SUPER_KW` detection scanned
/// `CALL_EXPR`'s own direct token children, but the parser nests the
/// keyword one level deeper inside a `THIS_EXPR`/`SUPER_EXPR` node for
/// the bare (non-qualified) form, so the scan never matched and the
/// generic "unrecognized shape → receiver.invoke::<vlie_inference_bodies::worklist_walk::WorklistWalk>()" fallback treated the
/// whole `this(...)`/`super(...)` as a synthetic invoke call on a `this`/
/// `super` receiver — misreporting `invoke` (and, once that was fixed,
/// `this`/`super` themselves) as an unresolved method on every
/// argument-taking delegation call.
#[test]
fn constructor_delegation_call_does_not_report_unresolved_method() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Base {
                Base(int x) {}
            }
            class Client extends Base {
                Client() {
                    this(1);
                }
                Client(int x) {
                    super(x);
                }
            }"#,
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "this(1) must not report an unresolved method, got {unresolved:?}"
    );
}

/// JLS 8.9.3: every enum implicitly declares `values()` and
/// `valueOf(String)` — compiler-synthesized static methods with no
/// source declaration to scan for, so the ordinary item-tree member
/// lookup can never find them.
#[test]
fn enum_implicit_values_and_value_of_resolve() {
    let (mut db, sf) = TestDb::single_java(
        r#"enum Color { RED, GREEN }
            class Client {
                void m(String s) {
                    Color c = Color.valueOf(s);
                    for (Color x : Color.values()) {}
                }
            }"#,
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "Color.valueOf(s)/Color.values() must resolve, got {unresolved:?}"
    );
}

/// A Java local variable declaration's own type annotation used to lose
/// every explicit generic type argument (`lower_java`'s body-position
/// `java_type_ref` hardcoded `type_args: []`, unlike the correct
/// declaration-position `vlie_item_tree::java_type_ref` used for fields/params/
/// returns), so `List<String> xs = someArrayListOfString;` compared a
/// 0-arg declared type against the 1-arg initializer type and failed
/// `SubtypeChecker::check_type_args_compatible`'s arity check —
/// misreporting a real assignment as `J08001 IncompatibleTypes`.
#[test]
fn local_var_decl_generic_type_args_are_preserved() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface MyList<T> {}
            class MyArrayList<T> implements MyList<T> {}
            class Client {
                MyList<String> use(MyArrayList<String> a) {
                    MyList<String> b = a;
                    return b;
                }
            }"#,
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        0,
    );
    let result = inference(db.db(), func);
    let incompatible: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ..
                }
            )
        })
        .collect();
    assert!(
        incompatible.is_empty(),
        "an ArrayList<String> assigned to a declared List<String> local must not report J08001, got {incompatible:?}"
    );
}

/// JLS §4.8/§5.1.9: a raw type (`new CustomMap()`, no type-argument list
/// at all) is unchecked-convertible to any parameterization reachable
/// through its supertype chain — `javac` only warns. `check_nominal_subtype`
/// used to lose this fact partway through a multi-hop supertype walk:
/// `CustomMap<T> extends MyLinkedHashMap<Fixed, T>` substitutes a
/// concrete `Fixed` (not a wildcard) for `MyLinkedHashMap`'s first
/// parameter, so by the time the walk reached `MyMap`'s step the
/// arguments were no longer empty and `check_type_args_compatible`'s own
/// raw-type carve-out (which only ever looks at that one step's local
/// args) never fired, comparing the walked-in `Fixed` structurally
/// against the target's `Key` and failing — misreporting a legal
/// raw-type assignment as `J08001`. Mirrors jackson-databind's
/// `CustomMap<T> extends LinkedHashMap<Object, T>` (real corpus false
/// positive), reproduced with local types since a stub-less `TestDb` has
/// no `java.lang.Object`/`String` — an unresolved name reads as `Error`,
/// which is trivially compatible with everything and would mask the bug.
#[test]
fn raw_type_assignment_survives_multi_hop_supertype_walk() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface MyMap<K, V> {}
            class Key {}
            class Fixed {}
            class MyLinkedHashMap<K, V> implements MyMap<K, V> {}
            class CustomMap<T> extends MyLinkedHashMap<Fixed, T> {}
            class Client {
                MyMap<Key, Key> use() {
                    MyMap<Key, Key> m = new CustomMap();
                    return m;
                }
            }"#,
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(5),
        0,
    );
    let result = inference(db.db(), func);
    let incompatible: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::TypeMismatch,
                    ..
                }
            )
        })
        .collect();
    assert!(
        incompatible.is_empty(),
        "a raw CustomMap assigned to Map<String, String> must not report J08001, got {incompatible:?}"
    );
}

/// A Java `for (T x : arr)` over an **array** desugars through the same
/// `iterator()`/`hasNext()`/`next()` synthetic HIR shape as an
/// `Iterable` (HIR lowering has no type information yet to tell the two
/// apart), but arrays have none of those three methods — only
/// enhanced-for over an array compiles specially in real Java. Left
/// unhandled, `iterator`/`hasNext`/`next` all misreport as unresolved
/// methods on every array-typed for-each loop.
#[test]
fn for_each_over_array_resolves_without_unresolved_method() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Client {
                int sum(int[] xs) {
                    int total = 0;
                    for (int x : xs) {
                        total += x;
                    }
                    return total;
                }
            }"#,
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let result = inference(db.db(), func);
    let unresolved: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d,
                vlie_diagnostics::Diagnostic {
                    kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                    ..
                }
            )
        })
        .collect();
    assert!(
        unresolved.is_empty(),
        "for-each over an array must not report iterator/hasNext/next as unresolved, got {unresolved:?}"
    );
}

#[test]
fn infer_body_lower_bound_recovery_avoids_error() {
    // G8: when a type variable has lower bounds, resolve_completely should
    // use LUB of lower bounds rather than Error.
    let (mut db, sf) = TestDb::single_kotlin("fun m() = if (true) 1 else 2");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // The if/else branches both produce Int; result should not be all-Error.
    let has_error_only = result
        .expr_types
        .iter()
        .all(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Error));
    assert!(
        !has_error_only,
        "lower bounds should prevent all-Error results"
    );
}

#[test]
fn infer_body_if_produces_int() {
    let (mut db, sf) = TestDb::single_kotlin("fun m(b: Boolean) = if (b) 1 else 2");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // if/else with literal arms → Int.
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| { kotlin_view::primitive_of(db.db(), ty) == Some(PrimitiveType::Int) })
    );
}

#[test]
fn generic_call_infers_type_param_from_single_arg() {
    // class Box {}
    // class A { static <T> T id(T x) { return x; } void m() { Box b = new Box(); Box r = id(b); } }
    let (mut db, sf) = TestDb::single_java(
        "package test; class Box { } class A { static <T> T id(T x) { return x; } void m() { Box b = new Box(); Box r = id(b); } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);

    let box_tid = applied_base(db.db(), &result, |_| true)
        .expect("at least one Applied-typed expression (Box) should exist");
    // The call id(b) should resolve to the same TypeId as `b`/`new Box()` — i.e. Box.
    let id_call_resolved_to_box = result.expr_types.iter().any(
        |(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == box_tid),
    );
    assert!(
        id_call_resolved_to_box,
        "id(b) should infer T=Box from the argument"
    );
}

#[test]
fn generic_call_infers_type_param_from_return_context_only() {
    // No params at all — the only binding source is the expected return type.
    let (mut db, sf) = TestDb::single_java(
        "package test; class Box { } class A { static <T> T make() { return null; } void m() { Box r = make(); } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);

    let has_box_applied = result
        .expr_types
        .iter()
        .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { .. }));
    assert!(
        has_box_applied,
        "make() with no args should still infer T=Box from the expected return type"
    );
}

#[test]
fn generic_call_multiple_args_same_param_uses_lub() {
    // Two args of the same type constraining the same type parameter —
    // exercises the multi-binding LUB code path without depending on
    // the (separately tracked, #252) supertype-chain resolution gap.
    let (mut db, sf) = TestDb::single_java(
        "package test; class Box { } class A { static <T> T pick(T a, T b) { return a; } void m() { Box x = new Box(); Box y = new Box(); Box r = pick(x, y); } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);

    let box_tid = applied_base(db.db(), &result, |_| true).expect("Box type should appear");
    let pick_resolved_to_box = result.expr_types.iter().any(
        |(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == box_tid),
    );
    assert!(
        pick_resolved_to_box,
        "pick(x, y) with two same-typed args should infer T=Box via LUB"
    );
}

#[test]
fn generic_call_no_constraining_info_falls_back_to_error_without_panic() {
    // No args, no expected-return context (bare statement, result discarded).
    let (mut db, sf) = TestDb::single_java(
        "class A { static <T> T make() { return null; } void m() { make(); } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 0, 1);
    // Must not panic.
    let result = inference(db.db(), func);
    let has_error = result
        .expr_types
        .iter()
        .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Error));
    assert!(
        has_error,
        "make() with no binding source anywhere should resolve T to Error"
    );
}

#[test]
fn method_ref_with_sam_context_resolves_to_interface_type() {
    let (mut db, sf) = TestDb::single_java(
        "package test; interface Greeter { String greet(String name); } class A { String hello(String name) { return name; } void m() { Greeter g = this::hello; } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);

    let greeter_tid = vlie_salsa::TypeId::new(
        db.db(),
        vlie_salsa::DeclOrigin::Source(sf.file_id(db.db())),
        vlie_salsa::FqName::from_segments("test", &["Greeter"]),
    );
    let resolved_to_greeter = result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == greeter_tid)
        });
    assert!(
        resolved_to_greeter,
        "this::hello with an expected Greeter SAM context should resolve to Greeter"
    );
}
