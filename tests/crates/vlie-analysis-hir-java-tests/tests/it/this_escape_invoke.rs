// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as K};

const CHECK: &str = "ThisEscapeCheck";
const SINK: &str = "package p; public class Sink { public static void take(Object o) {} public static void takeAll(Object... os) {} }";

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
fn mutual_recursion_across_private_methods_terminates_and_reports_once() {
    let source = r#"
        package p;
        public class Subject {
            public Subject(boolean flag) {
                ping(this, flag);
            }
            private static void ping(Subject s, boolean flag) {
                pong(s, flag);
            }
            private static void pong(Subject s, boolean flag) {
                if (flag) {
                    ping(s, false);
                } else {
                    s.open();
                }
            }
            public void open() {}
        }
    "#;
    let found = analyze(source, &[OBJECT]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0]
            .context
            .as_ref()
            .expect("ping -> pong chain")
            .related
            .len(),
        2
    );
}

#[test]
fn overloaded_local_class_constructors_and_nested_body_classes_resolve_enclosing_owners() {
    let record = "package java.lang; public abstract class Record {}";
    let source = r#"
        package p;
        public class Subject {
            interface NestedApi {
                class Impl {}
            }
            public Subject() {
                class Local {
                    int tag;
                    void unused() {}
                    Local(int safe) {}
                    Local(String unsafe) {
                        class DeepLocal {
                            DeepLocal(Subject s) { s.open(); }
                        }
                        new DeepLocal(Subject.this);
                    }
                }
                new Local(1);
                new Local("leak");
            }
            public Subject(int n) {
                new Object() {
                    {
                        class InAnon {
                            InAnon(Subject s) { s.open(); }
                        }
                        new InAnon(Subject.this);
                    }
                };
            }
            public Subject(boolean b) {
                class Holder {
                    int tag;
                    Holder(Subject s) {
                        new Object() {
                            void run(Subject target) {
                                Holder.this.tag = 1;
                                target.open();
                            }
                        }.run(s);
                    }
                }
                new Holder(this);
            }
            public Subject(long safe) {
                record LocalRec(int v) {}
                Sink.take(new LocalRec(1));
                Sink.take(new NestedApi.Impl());
            }
            public void open() {}
        }
    "#;
    let found = analyze(source, &[OBJECT, STRING, SINK, record]);
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn method_references_cover_super_outer_this_static_constructor_and_private_targets() {
    let runnable = "package java.lang; public interface Runnable { void run(); }";
    let supplier = "package java.util.function; public interface Supplier<T> { T get(); }";
    let base = "package p; public class Base { public void baseOpen() {} }";
    let source = r#"
        package p;
        import java.util.function.Supplier;
        public class Subject extends Base {
            static class StaticNested { StaticNested() {} }
            class Inner {
                Inner() {
                    Runnable r = Subject.this::open;
                    r.run();
                }
            }
            public Subject() {
                Runnable r = super::baseOpen;
                r.run();
            }
            public Subject(int n) {
                new Inner();
            }
            public Subject(long n) {
                Sink.take((Supplier<Subject>) this::selfRef);
            }
            public Subject(boolean safe) {
                Sink.take((Runnable) this::privateSafe);
                Sink.take((Supplier<StaticNested>) StaticNested::new);
                Sink.take((Supplier<Subject>) Subject::new);
            }
            private void privateSafe() {}
            private Subject selfRef() { return this; }
            public void open() {}
        }
    "#;
    let found = analyze(source, &[OBJECT, SINK, runnable, supplier, base]);
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn varargs_external_calls_and_in_scope_helpers_follow_pre_lower_parameter_pairing() {
    // Matches javac 27 `ThisEscapeAnalyzer` (verified against `javac -Xlint:this-escape`):
    // `ThisEscapeAnalyzer` runs before `Lower`'s varargs array packing, so external
    // calls inspect every argument while in-scope helpers bind parameters 1-to-1.
    let object = "package java.lang; public class Object { public int hashCode() { return 0; } }";
    let source = r#"
        package p;
        public class Subject {
            public Subject() {
                Sink.takeAll("a", "b", this);
            }
            public Subject(int n) {
                pairHelper("a", this);
            }
            public Subject(long n) {
                arrayItems(new Subject[] { this });
            }
            public Subject(short n) {
                directSlot(this);
            }
            public Subject(byte trailing) {
                pairHelper("a", "b", this);
            }
            private void pairHelper(String label, Object... rest) {
                Sink.take(rest);
            }
            private void arrayItems(Subject... items) {
                items[0].open();
            }
            private void directSlot(Subject... items) {
                items.hashCode();
            }
            public void open() {}
        }
    "#;
    let found = analyze(source, &[object, SINK]);
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(slices(source, &found)[0].trim(), "this");
}

#[test]
fn object_final_methods_and_unresolved_iterable_foreach_recovery() {
    let clazz = "package java.lang; public final class Class<T> {}";
    let object = "package java.lang; public class Object { public final Class<?> getClass() { return null; } public final void notifyAll() {} public String toString() { return null; } }";
    let source = r#"
        package p;
        public class Subject {
            public Subject() {
                Sink.take(this.getClass());
                notifyAll();
            }
            public Subject(int n) {
                toString();
            }
            public Subject(boolean broken) {
                for (Object item : this) {}
            }
        }
    "#;
    let found = analyze(source, &[object, clazz, SINK]);
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn in_scope_package_private_base_class_methods_are_followed_without_leaking() {
    let source = r#"
        package p;
        public class Subject {
            static class InternalBase {
                public void safeHook() {}
                public void leakingHook() { Sink.take(this); }
            }
            public static class SafeSub extends InternalBase {
                public SafeSub() { safeHook(); }
            }
            public static class LeakySub extends InternalBase {
                public LeakySub() { leakingHook(); }
            }
        }
    "#;
    let found = analyze(source, &[OBJECT, SINK]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0]
            .context
            .as_ref()
            .expect("followed base hook")
            .related
            .len(),
        1
    );
}

#[test]
fn binary_superclass_methods_leak_and_revalidate_on_archive_edit() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source =
        "package p; public class Subject extends ExternalBase { public Subject() { hook(); } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(&mut db, &[K::PossibleThisEscape]);

    let make_base = |method_flags: u16| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "p/ExternalBase",
            access_flags: 0x0021,
            methods: &[
                ClassMemberSpec {
                    name: "<init>",
                    descriptor: "()V",
                    access_flags: 0x0001,
                    ..Default::default()
                },
                ClassMemberSpec {
                    name: "hook",
                    descriptor: "()V",
                    access_flags: method_flags,
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
    };

    // Both overridable (`0x0001`) and `final` (`0x0011`) methods on an external
    // binary superclass are out of scope and leak `this`; making `hook` `static`
    // (`0x0009`) removes the receiver reference and clears the warning.
    for (flags, expected) in [(0x0001, 1), (0x0011, 1), (0x0009, 0), (0x0001, 1)] {
        let bytes = make_base(flags);
        install_class_archive(&mut db, "ext-base", &[("p/ExternalBase.class", &bytes)]);
        assert_eq!(
            file_check(&db, file, CHECK).len(),
            expected,
            "flags {flags:#x}"
        );
    }
}
