// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn wildcard_capture_preserves_the_declared_upper_bound_shape() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        "class Client {
                void test(G<?> g, S<?> s, F<?> f, U<?> u) {
                    var x = g.get();
                    var y = s.get();
                    var z = f.get();
                    var w = u.get();
                }
            }
            interface A {} interface B {}
            interface Comparable<T> {} interface Cloneable {}
            interface G<K extends A & B> { K get(); }
            interface S<K extends A> { K get(); }
            interface F<K extends Comparable<K> & Cloneable> { K get(); }
            interface U<K> { K get(); }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = func_loc(db, sf);
    let result = inference(db, func);
    let body = function_body(db, func);
    let uppers: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }))
        .map(|(id, _)| {
            let ty = result.expr_types.get(id).unwrap();
            let TypeKind::Captured { upper, .. } = ty.kind(db) else {
                panic!("expected a captured result, got {:?}", ty.kind(db));
            };
            *upper
        })
        .collect();
    let [multi, single, recursive, unbounded] = uppers.as_slice() else {
        panic!("expected four captures, got {uppers:?}");
    };
    fn applied<'db>(db: &'db dyn Db, ty: vlie_type_model::Type<'db>) -> vlie_salsa::TypeId<'db> {
        let TypeKind::Applied { base, .. } = ty.kind(db) else {
            panic!("expected an applied type, got {:?}", ty.kind(db));
        };
        *base
    }
    let local = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    for (ty, names) in [
        (multi, ["A", "B"]),
        (recursive, ["Comparable", "Cloneable"]),
    ] {
        let TypeKind::Intersection(parts) = ty.kind(db) else {
            panic!("expected {names:?}, got {:?}", ty.kind(db));
        };
        assert_eq!(
            parts
                .iter()
                .map(|&part| applied(db, part))
                .collect::<Vec<_>>(),
            names.map(local)
        );
    }
    assert_eq!(applied(db, *single), local("A"));
    assert_eq!(
        applied(db, *unbounded),
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").unwrap()
    );
    assert!(
        result.binding_types.iter().any(|(_, ty)| ty == multi),
        "var x must project the capture to A & B"
    );
}

/// JLS 5.1.10 makes the capture assignable to both declared bounds.
#[test]
fn wildcard_capture_keeps_every_bound_of_an_intersection() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface A {}
            interface B {}
            interface G<K extends A & B> { K get(); }
            class C {
                void m(G<?> g) {
                    A a = g.get();
                    B b = g.get();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "a captured `K extends A & B` is assignable to both A and B, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// The companion half: once a capture is an intersection, member lookup
/// has to search every component. Nothing handled an `Intersection`
/// receiver before, so making capture produce one would otherwise trade
/// one false positive for another.
#[test]
fn member_lookup_searches_every_component_of_an_intersection_receiver() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface A { void fa(); }
            interface B { void fb(); }
            interface G<K extends A & B> { K get(); }
            class C {
                void m(G<?> g) {
                    g.get().fa();
                    g.get().fb();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "both components' members must be reachable on an intersection receiver, \
             got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a receiver-qualified call to a *method a local
/// class declares itself* (not inherited from a real supertype) —
/// `type_decl` had no `DeclProvider` case for `DeclOrigin::Local` at
/// all, so `ctx.produceSomething()` on `final Context ctx = new
/// Context();` (a plain same-method call, no lambda involved) fell
/// through to the bytecode-lookup path, which found no class stub for
/// a local class and reported an unresolved method — vavr's
/// `PromiseTest.java`-shaped false positive.
#[test]
fn local_class_own_method_resolves_through_a_receiver() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                void m() {
                    class Context {
                        String produceSomething() { return "x"; }
                    }
                    final Context ctx = new Context();
                    String s = ctx.produceSomething();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "a local class's own declared method must resolve through a receiver, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: an anonymous class (`new Thread() { ... }`) is a
/// lowering-time record (`vlie_hir_queries::AnonymousClassInfo`) in its
/// enclosing function's `Body`, not a class-file member — `type_decl`
/// has no `DeclProvider` impl for `DeclOrigin::Anonymous` at all, so its
/// declared `extends`/`implements` clause was invisible to
/// `parameterized_supertypes`, and every anonymous-class assignability
/// check (`Thread t = new Thread() { ... };`, a common test-fixture
/// pattern for overriding one method) failed: the anonymous type's own
/// supertype chain came back empty, so `Thread` was never found in it.
#[test]
fn anonymous_class_is_a_subtype_of_its_extended_class() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        r#"package java.lang;
            public class Thread {
                public void start() {}
            }"#,
    );
    let (sf, _) = db.add_java(
        r#"class C {
                void m() {
                    Thread t = new Thread() {
                        @Override
                        public void run() {}
                    };
                    t.start();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "an anonymous subclass must be assignable to its extended class, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a receiver-qualified call to a method an
/// *anonymous* class declares itself (not inherited/overridden) — the
/// same `DeclOrigin::Anonymous` gap as the local-class case above, via
/// `var`'s local type inference keeping the anonymous class's own
/// synthetic type instead of widening to its declared base type.
#[test]
fn anonymous_class_own_method_resolves_through_a_receiver() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"class C {
                void m() {
                    var obj = new Object() {
                        String greet() { return "hi"; }
                    };
                    String s = obj.greet();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                | vlie_diagnostics::DiagnosticKind::NoApplicableOverload
        )),
        "an anonymous class's own declared method must resolve through a receiver, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a method's own `throws` clause naming one of the
/// enclosing class's own nested exception types (`throws
/// ConnectionSetupException`, declared as a `static class` further down
/// the same file) only resolved through ordinary import-based
/// resolution, unlike every other declaration-position `TypeRef`
/// (params, fields, casts, catches, local vars, new-expressions) fixed
/// earlier — so the method's own declared `throws` set came back empty
/// for that entry, and a `throw` of that exact exception type inside the
/// method falsely read as escaping unreported (J23001).
#[test]
fn throws_clause_naming_an_enclosing_classs_own_nested_exception_type_is_covered() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Throwable extends Object {}");
    db.add_java("package java.lang; public class Exception extends Throwable {}");
    let (sf, _) = db.add_java(
        r#"class PoolBase {
                private void setup() throws SetupException {
                    try {
                        risky();
                    } catch (Exception e) {
                        throw new SetupException(e);
                    }
                }
                private void risky() throws Exception {}

                static class SetupException extends Exception {
                    SetupException(Exception e) {}
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnreportedCheckedException
        )),
        "a throw of the method's own declared (nested-type) throws clause must not escape unreported, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a plain reference-type class literal (`Foo.class`)
/// is lexically identical to a field access at parse time, so the
/// parser lowers its qualifier as a `NAME_EXPR`, not the `CLASS_TYPE`
/// node an array/primitive class literal (`int[].class`) gets. Java
/// lowering only ever looked for the latter, so a plain class literal's
/// own type silently fell back to `TypeRef::Error` — `Foo.class`
/// resolved to `Class<Error>` regardless of whether `Foo` was a real,
/// perfectly resolvable type.
#[test]
fn plain_class_literal_resolves_its_type() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Foo {}
            class C {
                Class<?> m() {
                    return Foo.class;
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "Foo.class must resolve to Class<Foo>, not Class<Error>, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: the receiver's member lookup resolved a call
/// target's own declared parameter/return types against the *calling*
/// site's `FileImportMap` instead of the target's declaring file — a
/// return type imported only in the declaring file (very common: almost
/// no caller of a `Set<String>`-returning method also imports `Set`
/// itself) resolved to `Type::Error`, poisoning every subsequent use of
/// the call's result (`a.getNames().contains(x)` reporting `contains`
/// itself as unresolved).
#[test]
fn call_return_type_resolves_against_the_declaring_files_imports() {
    let mut db = TestDb::new();
    db.add_java(
        r#"package util;
            import java.util.Set;

            public final class Util {
                public static Set<String> names() {
                    return null;
                }
            }"#,
    );
    db.add_java(r#"package java.util; public interface Set<T> { boolean contains(Object o); }"#);
    let (sf, _) = db.add_java(
        r#"package caller;
            import util.Util;

            class C {
                void m() {
                    var names = Util.names();
                    if (names.contains("x")) {}
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a call whose return type is imported only in the declaring file must still resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a fully-qualified type reference used in expression
/// position (`java.util.UUID.randomUUID()`, common in code that avoids
/// an import for a one-off use) is lexically identical to a chain of
/// field accesses at parse time — `java`/`java.util` are not real types,
/// only package prefixes, so ordinary field-access resolution failed at
/// every level and the whole receiver silently fell back to `Object`,
/// which has no `randomUUID` method.
#[test]
fn fully_qualified_static_call_resolves() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        r#"package java.util;
            public final class UUID {
                public static UUID randomUUID() { return null; }
            }"#,
    );
    let (sf, _) = db.add_java(
        r#"class C {
                void m() {
                    var id = java.util.UUID.randomUUID();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a fully-qualified static call must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a `catch` clause's declared exception type was
/// resolved via ordinary import-based resolution only, unlike
/// `report_unresolved_type_ref`'s own suppression check for the exact
/// same shape (see `resolve_name_as_type_id`) — so a bare reference to a
/// nested exception type *inherited* from a superclass (`catch
/// (ConnectionSetupException e)`, where the exception is declared in a
/// superclass in another file) correctly avoided a false
/// `UnresolvedTypeRef`, but the catch binding `e` itself still typed as
/// `Type::Error` underneath that suppression — every member access on it
/// (`e.getCause()`) then read as unresolved.
#[test]
fn catch_clause_of_an_inherited_nested_exception_type_resolves_its_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Throwable extends Object { public Throwable getCause() { return null; } }");
    db.add_java("package java.lang; public class Exception extends Throwable {}");
    db.add_java(
        r#"class Base {
                static class ConnectionSetupException extends Exception {}
                void risky() throws ConnectionSetupException {}
            }"#,
    );
    let (sf, _) = db.add_java(
        r#"class C extends Base {
                void m() {
                    try {
                        risky();
                    } catch (ConnectionSetupException e) {
                        e.getCause();
                    }
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a member access on an inherited nested exception's catch binding must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `new Counts()` for an ordinary (non-local) nested
/// static class of the enclosing class was resolved via ordinary
/// import-based resolution only, unlike `report_unresolved_type_ref`'s
/// own suppression check for the exact same shape (see
/// `resolve_name_as_type_id`) — so no false `UnresolvedTypeRef` fired,
/// but the constructed value itself still typed as `Type::Error`
/// underneath that suppression, and every member access on it
/// (`.updateMaxCounts(1)`) then read as unresolved.
#[test]
fn new_of_an_enclosing_classs_own_nested_type_resolves_its_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"class T {
                static class Counts {
                    void updateMaxCounts(int pool) {}
                }
                void m() {
                    new Counts().updateMaxCounts(1);
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a `new` of an enclosing class's own nested type must resolve its members, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a local variable explicitly declared with an
/// enclosing class's own nested type name (`final Counts c = ...`) was
/// resolved via ordinary import-based resolution only, unlike
/// `report_unresolved_type_ref`'s own suppression check for the exact
/// same shape (see `resolve_name_as_type_id`) — so no false
/// `UnresolvedTypeRef` fired, but the binding itself still typed as
/// `Type::Error` underneath that suppression, and every member access
/// on it then read as unresolved.
#[test]
fn local_var_declared_with_an_enclosing_classs_own_nested_type_resolves_its_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"class T {
                static class Counts {
                    void updateMaxCounts(int pool) {}
                }
                void m() {
                    final Counts underLoad = new Counts();
                    underLoad.updateMaxCounts(1);
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a local var declared with an enclosing class's own nested type must resolve its members, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: the enclosing-nested-type fallback used by
/// `resolve_new_expr_type` has no notion of the caller's own explicit
/// type arguments, so it must not be taken when the `new` expression
/// itself supplies type arguments (`new Container<String>()`) — doing
/// so would silently discard them and report the raw type instead of
/// the parameterized one.
#[test]
fn new_with_explicit_type_arguments_keeps_them() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (sf, _) = db.add_java(
        r#"class Container<T> {}
            class RawTypeCoercion {
                void m() {
                    Container raw = new Container<String>();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "assigning a parameterized `new` to its raw type must stay silent, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// A diamond with no constructor arguments takes its class's type
/// arguments from the target (JLS §15.9.3), while a raw creation stays
/// raw: `new Box<>()` typed like `new Box()` made every diamond an
/// unchecked conversion. With no target nothing informs `T`, which
/// resolves to `Object` as an unbounded generic method's type parameter
/// does (JLS 18.4), and the creation is still not raw.
#[test]
fn zero_argument_diamond_infers_type_arguments_and_raw_creation_stays_raw() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"package p;
            class A {
                void m() {
                    Box<Item> fromTarget = new Box<>();
                    var standalone = new Box<>();
                    Box<Item> raw = new Box();
                }
            }
            class Box<T> {}
            class Item {}"#,
    );
    db.seal_workspace();
    let db = db.db();
    let func = func_loc(db, sf);
    let bwsm = function_body(db, func);
    let result = inference(db, func);
    let created: Vec<String> = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, vlie_hir_queries::Expr::New { .. }))
        .map(|(id, _)| {
            let ty = result.expr_types.get(id);
            match ty.map(|t| t.kind(db).clone()) {
                Some(TypeKind::Applied { base, args, .. }) => {
                    let args: Vec<String> = args
                        .iter()
                        .map(|a| match a {
                            vlie_type_model::TypeArg::Invariant(t) => match t.kind(db) {
                                TypeKind::Applied { base, .. } => base.fqn(db).display(),
                                other => format!("{other:?}"),
                            },
                            other => format!("{other:?}"),
                        })
                        .collect();
                    format!("{}<{}>", base.fqn(db).display(), args.join(", "))
                }
                other => format!("{other:?}"),
            }
        })
        .collect();
    assert_eq!(
        created,
        ["p.Box<p.Item>", "p.Box<java.lang.Object>", "p.Box<>"],
        "a diamond infers its type arguments and a raw creation has none"
    );
}

/// Regression test: a nested type used as a *type argument* (`List<Worker>`'s
/// `Worker`, not the outer `List` name itself) never got the
/// enclosing-nested-type fallback, unlike a bare reference to the same
/// nested type — `resolve_param_type_ref`/`resolve_member_type_ref` only
/// applied it to a `TypeRef`'s own outer name, and `resolve_type_ref_impl`
/// (used for every nested type argument) has no notion of "the enclosing
/// class" at all. `List<Worker> threads` resolved to `List<Error>`, so
/// every element read from it (`for (Worker t : threads) t.requestStop()`)
/// read as unresolved.
#[test]
fn nested_type_used_as_a_parameters_type_argument_resolves_its_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        r#"interface MyList<T> { T get(); }
            class Outer {
                static class Worker {
                    void requestStop() {}
                }
                static void m(MyList<Worker> workers) {
                    workers.get().requestStop();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a nested type used as a parameter's own type argument must resolve its members, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}
