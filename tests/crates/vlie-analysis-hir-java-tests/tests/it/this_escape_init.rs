// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as K};

const CHECK: &str = "ThisEscapeCheck";
const SINK: &str = "package p; public class Sink { public static void take(Object o) {} }";
const SUPPRESS: &str =
    "package java.lang; public @interface SuppressWarnings { String[] value(); }";

fn analyze(source: &str, stubs: &[&str]) -> Vec<Diagnostic> {
    let (mut db, file) = fixture(source, stubs);
    enable(&mut db, &[K::PossibleThisEscape]);
    let found = file_check(&db, file, CHECK);
    assert!(
        found.iter().all(|d| d.kind == K::PossibleThisEscape),
        "{found:?}"
    );
    found
}

#[test]
fn sealed_abstract_enum_record_and_interface_member_eligibility() {
    let record = "package java.lang; public abstract class Record {}";
    for (source, expected) in [
        (
            "package p; public abstract class Subject { public Subject() { open(); } public abstract void open(); }",
            1,
        ),
        (
            "package p; public sealed class Subject permits FinalChild { public Subject() { open(); } public void open() {} } final class FinalChild extends Subject {}",
            0,
        ),
        (
            "package p; public sealed class Base permits Subject {} public non-sealed class Subject extends Base { public Subject() { open(); } public void open() {} }",
            1,
        ),
        (
            "package p; public enum Subject { A; Subject() { open(); } public void open() {} }",
            0,
        ),
        (
            "package p; public record Subject(int x) { public Subject { open(); } public void open() {} }",
            0,
        ),
        (
            "package p; public interface Subject { class Member { public Member() { open(); } public void open() {} } }",
            1,
        ),
        (
            "package p; public class Subject { protected static class ProtectedNested { public ProtectedNested() { open(); } public void open() {} } }",
            0,
        ),
    ] {
        let found = analyze(source, &[OBJECT, record]);
        assert_eq!(found.len(), expected, "{source}: {found:?}");
    }
}

#[test]
fn suppression_on_class_field_and_shared_initializer_across_constructors() {
    let class_suppressed = "package p; @SuppressWarnings(\"this-escape\") public class Subject { int f = open(); public Subject() { open(); } public int open() { return 1; } }";
    assert!(analyze(class_suppressed, &[OBJECT, STRING, SUPPRESS]).is_empty());

    let field_suppressed = "package p; public class Subject { @SuppressWarnings(\"this-escape\") int silenced = open(); int loud = open(); public int open() { return 1; } }";
    let found = analyze(field_suppressed, &[OBJECT, STRING, SUPPRESS]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(usize::from(found[0].range.start()) > field_suppressed.find("int loud").unwrap());

    // When one public constructor is suppressed and another is not, the shared
    // field initializer still escapes through the unsuppressed constructor.
    let shared_partial = "package p; public class Subject { int shared = open(); @SuppressWarnings(\"this-escape\") public Subject() {} public Subject(int n) {} public int open() { return 1; } }";
    assert_eq!(
        analyze(shared_partial, &[OBJECT, STRING, SUPPRESS]).len(),
        1
    );

    // When every accessible constructor running the initializer is suppressed,
    // the initializer frame is silenced before trimming.
    let shared_all = "package p; public class Subject { int shared = open(); @SuppressWarnings(\"this-escape\") public Subject() {} @SuppressWarnings(\"this-escape\") protected Subject(int n) {} Subject(boolean pkg) {} public int open() { return 1; } }";
    assert!(analyze(shared_all, &[OBJECT, STRING, SUPPRESS]).is_empty());
}

#[test]
fn local_and_anonymous_classes_with_static_and_instance_initializers_run_in_source_order() {
    let source = r#"
        package p;
        public class Subject {
            public Subject() {
                class Local {
                    static int ignored = Sink_noop();
                    static { Sink_noop(); }
                    { first(); }
                    int field = second();
                }
                new Local();
            }
            public Subject(int n) {
                new Object() {
                    static final int CONST = 1;
                    int field = first();
                    { second(); }
                };
            }
            private static int Sink_noop() { return 0; }
            public int first() { return 1; }
            public int second() { return 2; }
        }
    "#;
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 4, "{found:?}");
    let first_call = source.find("first(); }").unwrap() + "first".len();
    let first_second_call = source.find("second();").unwrap() + "second".len();
    let second_ctor_first = source.rfind("first();").unwrap() + "first".len();
    let second_ctor_second = source.rfind("second(); }").unwrap() + "second".len();
    assert_eq!(usize::from(found[0].range.start()), first_call);
    assert_eq!(usize::from(found[1].range.start()), first_second_call);
    assert_eq!(usize::from(found[2].range.start()), second_ctor_first);
    assert_eq!(usize::from(found[3].range.start()), second_ctor_second);
}

#[test]
fn anonymous_subclass_of_in_scope_class_follows_superclass_constructor_and_own_initializers() {
    let source = r#"
        package p;
        public class Subject {
            private static class InScopeLeak {
                InScopeLeak(Subject s) { s.open(); }
            }
            private static class InScopeSafe {
                InScopeSafe(Subject s) {}
            }
            public Subject() {
                new InScopeLeak(this) {};
            }
            public Subject(int n) {
                new InScopeSafe(this) {};
            }
            public Subject(boolean b) {
                new InScopeSafe(this) {
                    { open(); }
                };
            }
            public void open() {}
        }
    "#;
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        found[0]
            .context
            .as_ref()
            .expect("super ctor chain")
            .related
            .len(),
        1
    );
}

#[test]
fn outer_this_super_qualifiers_and_multidimensional_array_indirection() {
    let source = r#"
        package p;
        public class Subject {
            public static class Parent {
                public void overridable() {}
            }
            public static class Child extends Parent {
                public class PublicInner {
                    PublicInner() {}
                }
                class CheckSuper {
                    CheckSuper() {
                        // javac's `isExplicitOuterThisReference` only matches `.this`,
                        // so `Child.super` inside an inner class does not track outer `this`.
                        Child.super.overridable();
                    }
                }
                public Child() {
                    new CheckSuper();
                }
                public Child(int n) {
                    Child[][] grid = {{ Child.this }};
                    Child[] row = grid[0];
                    Sink.take(row[0].new PublicInner());
                }
                public Child(boolean b) {
                    PublicInner[] inners = { new PublicInner() };
                    // Wrapping an `OUTER` reference in an array drops outer tracking.
                    Sink.take(inners);
                }
            }
        }
    "#;
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(slices(source, &found)[0].trim(), "row[0].new PublicInner()");
}

#[test]
fn type_test_and_switch_pattern_bindings_match_pre_lower_escape_model() {
    let runnable = "package java.lang; public interface Runnable { void run(); }";
    let source = r#"
        package p;
        public class Subject implements Runnable {
            public void run() {}
            private Object leakAndReturn() {
                run();
                return null;
            }
            public Subject() {
                if ((Object) this instanceof Runnable r) {
                    r.run();
                }
            }
            public Subject(int n) {
                Object o = this;
                switch (o) {
                    case Runnable r -> r.run();
                    default -> {}
                }
            }
            public Subject(boolean b) {
                if (leakAndReturn() instanceof Runnable r) {}
            }
        }
    "#;
    let found = analyze(source, &[OBJECT, runnable]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0]
            .context
            .as_ref()
            .expect("operand call chain")
            .related
            .len(),
        1
    );
}

#[test]
fn void_return_annotated_expr_and_for_loop_update_step_propagate_cleanly() {
    let target = "package java.lang.annotation; public enum ElementType { TYPE_USE }";
    let target_ann =
        "package java.lang.annotation; public @interface Target { ElementType[] value(); }";
    let marker = "package p; @java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE) @interface Mark {}";
    let source = r#"
        package p;
        public class Subject {
            public Subject(boolean early) {
                if (early) {
                    return;
                }
                Sink.take((@Mark Object) this);
            }
            public Subject(int limit) {
                Object alias = null;
                int i = 0;
                for (; i < limit; alias = this) {
                    Sink.take(alias);
                    i++;
                }
            }
        }
    "#;
    let found = analyze(source, &[OBJECT, SINK, target, target_ann, marker]);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn initializer_leak_revalidates_when_class_becomes_sealed_or_final() {
    let source =
        "package p; public class Subject { int value = open(); public int open() { return 1; } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(&mut db, &[K::PossibleThisEscape]);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);

    db.set_file_text(
        file,
        "package p; public sealed class Subject permits Sub { int value = open(); public int open() { return 1; } } final class Sub extends Subject {}",
    );
    assert!(file_check(&db, file, CHECK).is_empty());

    db.set_file_text(file, source);
    assert_eq!(file_check(&db, file, CHECK).len(), 1);
}
