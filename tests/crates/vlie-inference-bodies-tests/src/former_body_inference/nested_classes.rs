// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// Regression test: `resolve_name_as_type_id` only ever resolved a bare
/// type name through file-level context (imports, same package) —
/// `resolve_type_ref_to_id` carries no notion of "the enclosing class"
/// at all, since most of its callers (a class's own supertype/param
/// type refs) are never in a position to have one. A bare reference to
/// the enclosing class's own nested type (`ClosedConnection` used
/// unqualified inside the class that declares it — JLS §6.5.5 puts
/// every nested type in scope as a simple name throughout the whole
/// class body, independent of declaration order) fell through that gap
/// entirely, reporting J06001 UnresolvedQualifierSegment.
#[test]
fn bare_reference_to_enclosing_classs_own_nested_type_resolves() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Outer {
                void m() {
                    Object y = Nested.MARKER;
                }

                private static final class Nested {
                    static final Object MARKER = new Object();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedQualifierSegment
        )),
        "a bare reference to Outer's own nested type Nested must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `report_unresolved_type_ref` (J06007) only checked a
/// bare type name against types declared in the *same file* — a nested
/// type *inherited* from a superclass declared in a different file
/// entirely (`new ConnectionSetupException(...)` inside `HikariPool`,
/// where `ConnectionSetupException` is a nested class of `HikariPool`'s
/// superclass `PoolBase`, in its own source file) fell through that gap.
/// Shares `resolve_name_as_type_id`'s matching fallback for the same
/// name used in value position.
#[test]
fn bare_reference_to_inherited_nested_type_from_another_file_resolves() {
    let mut db = TestDb::new();
    db.add_java(
        r#"class Base {
                static class Nested extends Exception {
                    Nested(String s) { super(s); }
                }
            }"#,
    );
    let (sf, _) = db.add_java(
        r#"class Sub extends Base {
                void m() throws Nested {
                    throw new Nested("x");
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef)),
        "Base's inherited nested type Nested must resolve from Sub, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test (JLS §6.5.5/§6.4.1 member-type-shadows-package-type):
/// a nested class's own member type must shadow a same-package top-level
/// type of the same simple name — a bare `instanceof Item item` pattern
/// inside `Queue`'s own body must bind `item` to `Queue`'s own nested
/// `class Item` (which declares `task`), not the unrelated same-package
/// top-level `interface Item`. Both `resolve_type_ref_with_owner` and
/// `resolve_name_as_type_id` previously tried ordinary package/import
/// resolution *first*, only falling back to the enclosing class's own
/// nested type when that came up empty — backwards from JLS precedence,
/// so whenever a colliding same-package top-level type existed (as here)
/// the nested type was never even considered.
#[test]
fn instanceof_pattern_prefers_enclosing_classs_own_nested_type_over_same_package_type() {
    let mut db = TestDb::new();
    db.add_java(r#"interface Item {}"#);
    let (sf, _) = db.add_java(
        r#"class Queue {
                static class Item {
                    Object task;
                }
                void cancel(Object o) {
                    if (o instanceof Item item) {
                        item.task.toString();
                    }
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
        "`item` must bind to Queue's own nested Item (which declares `task`), \
             not the same-package top-level Item, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test (JLS §6.5.5/§6.4.1 member-type-shadows-package-type):
/// a sibling nested type's `extends` clause must resolve an unqualified
/// supertype name against the enclosing class's own member types before
/// same-package top-level types — `WaitingItem extends Item` inside
/// `Queue` (which also declares its own nested `class Item`) must
/// inherit from `Queue.Item`, not the unrelated same-package top-level
/// `class Item`. `SourceTypeDecl::superclass`'s private
/// `resolve_type_ref_to_id` previously had no notion of "the enclosing
/// class" at all, so it always picked the same-package type.
#[test]
fn nested_class_extends_clause_prefers_enclosing_classs_own_sibling_nested_type() {
    let mut db = TestDb::new();
    db.add_java(r#"class Item {}"#);
    let (sf, _) = db.add_java(
        r#"class Queue {
                static class Item {
                    Object task;
                }
                static class WaitingItem extends Item {}

                void cancel(WaitingItem w) {
                    w.task.toString();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedField)),
        "WaitingItem must inherit from Queue's own nested Item (which declares `task`), \
             not the same-package top-level Item, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: `member_type_from_index` resolved a field's own
/// declared type against the *accessing* site's `FileImportMap` instead
/// of the field's declaring file — a field whose type is imported only
/// in the declaring file (visible to a subclass purely through
/// inheritance, with no need for the subclass's own file to import it)
/// resolved to `Type::Error` from that subclass in another file, so a
/// member call on the field read as a call on an unresolved receiver.
#[test]
fn inherited_field_of_a_type_imported_only_in_the_declaring_file_resolves_its_members() {
    let mut db = TestDb::new();
    db.add_java(
        r#"package delegate;
            public interface Delegate {
                default void recordThing(int x) {}
            }"#,
    );
    db.add_java(
        r#"package base;
            import delegate.Delegate;

            public class Base {
                public Delegate delegate;
            }"#,
    );
    let (sf, _) = db.add_java(
        r#"package sub;
            import base.Base;

            class Sub extends Base {
                void m() {
                    delegate.recordThing(1);
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a call through an inherited field of a type the accessing file never imports must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a whole family of item-tree lookups (overload
/// candidate params, SAM-signature extraction, method-by-name/arity
/// lookup, visibility/static checks, ...) matched a `TypeId`'s own
/// `ClassItem` by comparing only the *first* segment of its class path
/// against each top-level item — correct for a top-level receiver, but
/// silently returning nothing for a nested one (e.g. a private nested
/// interface used as a parameter type, a common delegate/policy pattern).
/// A call through such a parameter read as a call with zero known
/// candidates: `Cannot find method`.
#[test]
fn call_through_a_nested_interface_typed_parameter_resolves() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Outer {
                interface Delegate {
                    default void recordThing(int x) {}
                }
                void m(Delegate delegate) {
                    delegate.recordThing(1);
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a call through a nested-interface-typed parameter must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a Java local class (`class Foo { ... }` declared
/// inside a method body) is an item, not an expression (see
/// `vlie_hir_queries::LocalClassInfo`) — it carries no `TypeId` at lowering
/// time. `new Foo()` used to resolve to nothing at all (`Type::Error`,
/// J06007 `UnresolvedTypeRef`), and even once resolved, its declared
/// `implements`/`extends` clause was invisible to subtype checks (a
/// `List<Base>` couldn't accept a `new Foo()` where `Foo implements
/// Base`) — a common test-fixture pattern (`class Foo implements X {}`
/// used purely to exercise a container/registry).
#[test]
fn local_class_resolves_and_is_a_subtype_of_its_declared_interface() {
    let (mut db, sf) = TestDb::single_java(
        r#"class Holder<T> { void put(T t) {} }
            interface Base {}
            class C {
                void m() {
                    class Foo implements Base {}
                    Holder<Base> holder = new Holder<>();
                    holder.put(new Foo());
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef
                | vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch
        )),
        "new Foo() must resolve to a real type assignable to its declared interface Base, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a local class may declare its own type parameters,
/// and may extend another local class that declares its own. The
/// supertype closure must substitute the argument the subtype supplied
/// — `TestMatcher extends GenericMatcher<Integer>` where
/// `GenericMatcher<T> implements Matcher<T>` must contribute
/// `Matcher<Integer>`, not `Matcher<T>`.
///
/// `LocalClassInfo` recorded no type parameters at all, so
/// `local_supertypes` resolved every clause with an empty parameter
/// list and the recursive step into `GenericMatcher` had nothing to
/// bind `T` to. A generic call taking the subclass then collected
/// contradictory bounds (mockito's `CompareMatcherTest`, J10002).
#[test]
fn local_class_supertype_substitutes_its_own_type_parameter() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Matcher<T> { boolean matches(T t); }
            class C {
                <T> T argThat(Matcher<T> m) { return null; }
                void take(Integer i) {}
                void m() {
                    abstract class GenericMatcher<T> implements Matcher<T> {}
                    class TestMatcher extends GenericMatcher<Integer> {
                        public boolean matches(Integer argument) { return false; }
                    }
                    take(argThat(new TestMatcher()));
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds
                | vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch
        )),
        "argThat(new TestMatcher()) must solve T = Integer through the local \
             class's own type parameter, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a local class may declare member types of its own.
/// Nothing could name one — `DeclOrigin::Local` addresses a local class
/// by its index in one function body's list, with no representation for
/// anything nested inside — so a field declared with that type resolved
/// to `Error` and every member call on it cascaded (mockito's
/// `SpyAnnotationTest`, J06005).
#[test]
fn member_type_of_a_local_class_resolves() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                void m() {
                    class Outer {
                        Inner field;
                        class Inner {
                            int get() { return 1; }
                        }
                    }
                    Outer o = new Outer();
                    int s = o.field.get();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::UnresolvedMethod
                | vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef
        )),
        "a member type of a local class must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// JLS §8.1.3: a member type of a local class is in scope only inside
/// that class's body. Registering nested types as siblings in the
/// enclosing function's list makes a flat name scan find them from the
/// method body too, which would wrongly accept `new Inner()` there —
/// the scoping filter this asserts is what prevents that.
#[test]
fn member_type_of_a_local_class_is_not_in_scope_in_the_method_body() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                void m() {
                    class Outer {
                        class Inner {}
                    }
                    Object o = new Inner();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedTypeRef)),
        "`new Inner()` from the method body must not resolve to Outer's member \
             type, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a local record's component accessor is synthesized
/// by the item-tree collector, so it has no `METHOD_DECL` node — and
/// local-class method lookup was `CstPtr`-keyed, built from a scan for
/// `METHOD_DECL` children. `record MyRecord(String name) {}` declared in
/// a method body could not resolve `name()` (mockito's `RecordTest`,
/// J06005).
#[test]
fn local_record_component_accessor_resolves() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                void m() {
                    record MyRecord(String name) {}
                    MyRecord r = new MyRecord("x");
                    String s = r.name();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "a local record's synthesized component accessor must resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// The same gap for an explicitly declared method on a local record —
/// guards that unifying the lookup onto whole-class extraction did not
/// lose the members that already worked.
#[test]
fn local_record_explicit_method_still_resolves() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                void m() {
                    record MyRecord(String name) {
                        String shout() { return "x"; }
                    }
                    MyRecord r = new MyRecord("x");
                    String s = r.shout();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::UnresolvedMethod)),
        "an explicitly declared method on a local record must still resolve, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}
