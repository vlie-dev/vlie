// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::DiagnosticsConfig;

#[test]
fn early_construction_rejects_unqualified_anonymous_inner_and_constructor_references() {
    let supplier = "package java.util.function; public interface Supplier<T> { T get(); }";
    let function = "package java.util.function; public interface Function<T, R> { R apply(T v); }";
    let source = r#"
        import java.util.function.Function;
        import java.util.function.Supplier;
        class Top {}
        interface Iface {}
        class Outer {
            class OuterInner {}
            static class StaticNested {}
            static class Base {
                class BaseInner {}
                Base(Object o) {}
            }
            class Built extends Base {
                class OwnInner {}
                Built() {
                    super(new OwnInner() {});
                }
                Built(int a) {
                    super(new BaseInner() {});
                }
                Built(long a) {
                    Supplier<OwnInner> s1 = OwnInner::new;
                    Supplier<OwnInner> s2 = Built.OwnInner::new;
                    Supplier<BaseInner> s3 = BaseInner::new;
                    super(s1);
                }
                Built(String ok, Built other) {
                    class PrologueLocal {}
                    Supplier<PrologueLocal> p = PrologueLocal::new;
                    Supplier<OuterInner> o = OuterInner::new;
                    Supplier<StaticNested> st = StaticNested::new;
                    Function<Built, OwnInner> unresolved = OwnInner::new;
                    super(other.new OwnInner() {});
                }
                Built(boolean ok) {
                    new OuterInner() {};
                    new StaticNested() {};
                    new Iface() {};
                    new Top() {};
                    super(null);
                }
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, STRING, supplier, function]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ReferenceBeforeConstructorCalled; 5],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found),
        [
            "new",
            "new",
            "OwnInner::new",
            "Built.OwnInner::new",
            "BaseInner::new"
        ]
    );
}

#[test]
fn early_construction_resolves_shadowing_local_classes_interface_members_and_local_inner_classes() {
    let supplier = "package java.util.function; public interface Supplier<T> { T get(); }";
    let source = r#"
        import java.util.function.Supplier;
        interface Carrier {
            class ImplicitStaticMember {}
        }
        class Base {
            Base(Object o) {}
        }
        class Built extends Base implements Carrier {
            class Inner {}
            Built() {
                {
                    class Inner {}
                    new Inner();
                }
                super(new ImplicitStaticMember());
            }
            void method() {
                class LocalParent {
                    int inherited;
                    class LocalInner {}
                    LocalParent(Object o) {}
                }
                class LocalChild extends LocalParent {
                    int initialized = 1;
                    LocalChild() {
                        super(new LocalInner());
                    }
                    LocalChild(int a) {
                        super(new LocalInner() {});
                    }
                    LocalChild(long a) {
                        Supplier<LocalInner> s = LocalInner::new;
                        initialized = 2;
                        super(inherited);
                    }
                }
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, supplier]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::ReferenceBeforeConstructorCalled,
            K::ReferenceBeforeConstructorCalled,
            K::ReferenceBeforeConstructorCalled,
            K::AssignInitializedFieldBeforeConstructor,
            K::ReferenceBeforeConstructorCalled,
        ],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found),
        ["new", "new", "LocalInner::new", "initialized", "inherited"]
    );
}

#[test]
fn early_construction_prefers_static_overload_and_ignores_private_superclass_members() {
    let source = r#"
        class Enclosing {
            static int secret = 1;
            static int helper() { return 0; }
            static class Base {
                private int secret;
                private int helper() { return 1; }
                Base(int n) {}
            }
            static class Child extends Base {
                static int compute(int x) { return x; }
                int compute(String s) { return s.length(); }
                Child() {
                    super(compute(1) + secret + helper());
                }
                Child(String s) {
                    super(compute(s));
                }
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::ReferenceBeforeConstructorCalled);
    assert_eq!(slices(source, &found), ["compute"]);
}

#[test]
fn local_enum_forward_references_and_duplicate_local_class_fields_use_declaration_order() {
    let source = r#"
        class C {
            void f() {
                enum LocalEnum {
                    FIRST(later),
                    SECOND(CONST);
                    static int later = 1;
                    static final int CONST = 2;
                    LocalEnum(int v) {}
                }
                class Dup {
                    int dup = tail;
                    int dup = 1;
                    int tail = 2;
                }
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::IllegalFieldReference; 3],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["later", "CONST", "tail"]
    );
}

#[test]
fn enum_without_constants_and_only_constant_static_fields_allows_instance_initialization() {
    let source = "enum Empty { ; static final int CONST = 7; int x = CONST; { int y = CONST; } Empty() { int z = CONST; } }";
    let (db, file) = fixture(source, &[OBJECT]);
    assert!(file_check(&db, file, "IllegalEnumStaticReferenceCheck").is_empty());
}

#[test]
fn recursive_constructor_reports_each_disjoint_cycle_and_settles_tails_into_cycles() {
    let source = r#"
        class Multi {
            Multi() { this(1); }
            Multi(int x) { this(1L); }
            Multi(long x) { this(1); }
            Multi(String s) { this(true); }
            Multi(boolean b) { this(""); }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "RecursiveConstructorCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::RecursiveConstructorInvocation,
            K::RecursiveConstructorInvocation
        ],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["this(1)", "this(\"\")"]
    );
}

#[test]
fn nondenotable_enclosing_type_checks_nested_outer_captures_and_lub_intersections() {
    let source = r#"
        interface Mark {}
        interface Second {}
        class Outer<T> {
            class Inner {
                class Deep {}
            }
        }
        class Box<T> { class Cell {} }
        class Left implements Mark, Second {}
        class Right implements Mark, Second {}
        class C {
            void nestedCapture(Outer<?> o) {
                o.new Inner().new Deep() {};
            }
            void lubCapture(boolean flag, Box<Left> l, Box<Right> r) {
                (flag ? l : r).new Cell() {};
            }
            <T extends Box<?> & Mark> void typeVarBound(T x) {
                x.new Cell() {};
            }
            void anonDeclaringCell() {
                var anon = new Object() { class Cell {} };
                anon.new Cell() {};
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "NonDenotableEnclosingTypeCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::NonDenotableEnclosingType, K::NonDenotableEnclosingType],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["o.new Inner()", "(flag ? l : r)"]
    );
}

#[test]
fn anonymous_deprecation_early_exit_when_both_lints_disabled_and_qualified_inner_creation() {
    let deprecated =
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }";
    let source = r#"
        class Host {
            class Inner {
                @Deprecated Inner() {}
                @Deprecated(forRemoval = true) Inner(int n) {}
            }
            Inner exempt(Host h) {
                return h.new Inner() {};
            }
        }
        class Caller {
            Object a(Host h) { return h.new Inner() {}; }
            Object b(Host h) { return h.new Inner(1) {}; }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT, deprecated]);

    // Explicitly turn off both `ForRemovalApiUse` and `DeprecatedApiUse`.
    let disabled = DiagnosticsConfig::new(
        db.db(),
        [
            K::ForRemovalApiUse.code().to_owned(),
            K::DeprecatedApiUse.code().to_owned(),
        ]
        .into_iter()
        .collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(disabled);
    assert!(file_check(&db, file, "AnonymousConstructorDeprecationCheck").is_empty());

    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let found = file_check(&db, file, "AnonymousConstructorDeprecationCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::DeprecatedApiUse, K::ForRemovalApiUse],
        "{found:?}"
    );
}

#[test]
fn anonymous_varargs_warns_at_enum_constant_class_body_and_annotations_check_nested_elements() {
    let record = "package java.lang; public abstract class Record {}";
    let source = r#"
        @interface InnerAnn { int value(); }
        @interface OuterAnn { int[] items(); InnerAnn nested(); }
        class Bag<T> {}
        enum Items {
            WITH_BODY(new Bag<String>()) {},
            PLAIN(new Bag<String>());
            Items(Bag<String>... bags) {}
        }
        class C {
            void f(int param) {
                final int fixed = 4;
                var local = param + 1;
                @OuterAnn(items = { fixed, local }, nested = @InnerAnn(param))
                int target;
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT, STRING, record]);
    enable(&mut db, &[K::PossibleHeapPollutionVarargs]);

    let varargs = file_check(&db, file, "AnonymousConstructorVarargsCheck");
    assert_eq!(varargs.len(), 1, "{varargs:?}");
    assert_eq!(varargs[0].kind, K::PossibleHeapPollutionVarargs);
    assert_eq!(
        slices(source, &varargs)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["WITH_BODY"]
    );

    let ann = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(ann.len(), 2, "{ann:?}");
    assert_eq!(
        slices(source, &ann)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["local", "param"]
    );
}
