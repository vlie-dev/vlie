// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, file_check, fixture, versions};
use vlie_diagnostics::DiagnosticKind;

fn assert_conflicts(source: &str, stubs: &[&str], release: u8, expected: &[(&str, &str, &str)]) {
    let (mut db, file) = fixture(source, stubs);
    versions(&mut db, release, 27, false);
    let found = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for (diagnostic, (at, field, owner)) in found.iter().zip(expected) {
        assert_eq!(diagnostic.kind, DiagnosticKind::SyntheticNameConflict);
        assert_eq!(
            usize::from(diagnostic.range.start()),
            source.find(at).unwrap(),
            "{diagnostic:?}"
        );
        assert_eq!(
            diagnostic
                .args
                .iter()
                .map(|arg| arg.as_str())
                .collect::<Vec<_>>(),
            [*field, *owner]
        );
    }
}

#[test]
fn synthetic_suffixes_skip_all_user_members_and_clash_with_the_nearest_superclass() {
    let source = "class Host { int value; static class First { Host this$0$; } static class Second extends First { Host this$0$; } class Child extends Second { int this$0; int m() { return value; } } class Quiet extends First { void this$0() {} int this$0$; int m() { return value; } } }";
    assert_conflicts(
        source,
        &[OBJECT],
        27,
        &[("class Child", "this$0$", "Host.Second")],
    );
}

#[test]
fn synthetic_field_conflict_uses_declared_erasure_and_excludes_other_members_and_types() {
    let source = "class Host { int value; static class Generic<T extends Host> { T this$0; } static class Other { String this$0; } static class Method { Host this$0() { return null; } } class Erased extends Generic<Host> { int m() { return value; } } class Different extends Other { int m() { return value; } } class NotField extends Method { int m() { return value; } } }";
    assert_conflicts(
        source,
        &[OBJECT, crate::checks::STRING],
        27,
        &[("class Erased", "this$0", "Host.Generic")],
    );
}

#[test]
fn local_and_anonymous_classes_in_instance_contexts_capture_but_static_contexts_do_not() {
    let source = "class Host { int value; static class Holder { Host this$0; } void f() { class Local extends Holder { int m() { return value; } } Holder a = new Holder() { int m() { return value; } }; } static void g() { class StaticLocal extends Holder {} Holder b = new Holder() {}; } }";
    // The local declaration and the anonymous body's opening brace have
    // different source forms but collide with the same inherited field.
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, false);
    let diagnostics = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    assert_eq!(
        usize::from(diagnostics[0].range.start()),
        source.find("class Local").unwrap()
    );
    assert_eq!(
        usize::from(diagnostics[1].range.start()),
        source.find("new Holder() {").unwrap() + "new Holder() ".len()
    );
    assert!(
        diagnostics
            .iter()
            .all(|d| d.args[0] == "this$0" && d.args[1] == "Host.Holder")
    );
}

#[test]
fn nested_capture_keeps_every_link_and_numbers_the_synthetic_fields_by_depth() {
    let source = "class Host { static class First { Host this$0; } static class Second { Outer this$1; } class Outer extends First { class Inner extends Second { Object get() { return Host.this; } } } }";
    assert_conflicts(
        source,
        &[OBJECT],
        27,
        &[
            ("class Outer", "this$0", "Host.First"),
            ("class Inner", "this$1", "Host.Second"),
        ],
    );
}

#[test]
fn constructor_first_link_is_a_parameter_while_initializer_requires_a_field() {
    let source = "class Host { int value; static class Holder { Host this$0; } class CtorOnly extends Holder { CtorOnly() { int result = Host.this.value; } } class Initializer extends Holder { int value = Host.this.value; } class Method extends Holder { int get() { return Host.this.value; } } }";
    assert_conflicts(
        source,
        &[OBJECT],
        27,
        &[
            ("class Initializer", "this$0", "Host.Holder"),
            ("class Method", "this$0", "Host.Holder"),
        ],
    );
    assert_conflicts(
        source,
        &[OBJECT],
        17,
        &[
            ("class CtorOnly", "this$0", "Host.Holder"),
            ("class Initializer", "this$0", "Host.Holder"),
            ("class Method", "this$0", "Host.Holder"),
        ],
    );
}

#[test]
fn serializable_subtypes_keep_the_enclosing_field_even_without_a_body_read() {
    let source = "class Host { interface Mark extends java.io.Serializable {} static class Holder { Host this$0; } class Kept extends Holder implements Mark {} class Pruned extends Holder {} }";
    let serializable = "package java.io; public interface Serializable {}";
    assert_conflicts(
        source,
        &[OBJECT, serializable],
        27,
        &[("class Kept", "this$0", "Host.Holder")],
    );
}

#[test]
fn constant_fields_and_pruned_conditional_branches_do_not_retain_enclosing_fields() {
    let source = "class Host { final int constant = 1; int value; static class Holder { Host this$0; } class ConstantOnly extends Holder { int get() { return constant; } } class Pruned extends Holder { int get() { if (false) return value; return true ? 0 : value; } } class Retained extends Holder { int get(boolean b) { return b ? value : 0; } } class ClassInBranch extends Holder { void f() { if (false) { class Local { int get() { return value; } } } } } }";
    assert_conflicts(
        source,
        &[OBJECT],
        27,
        &[
            ("class Retained", "this$0", "Host.Holder"),
            ("class ClassInBranch", "this$0", "Host.Holder"),
        ],
    );
}

#[test]
fn private_inherited_members_require_the_lexical_receiver_while_inherited_public_members_do_not() {
    let source = "class Host { private int secret; int common; Host this$0; class Hidden extends Host { int f() { return secret; } } class Inherited extends Host { int f() { return common; } } }";
    assert_conflicts(source, &[OBJECT], 27, &[("class Hidden", "this$0", "Host")]);
}

#[test]
fn implicit_inner_creation_and_super_constructor_capture_differ_from_qualified_creation() {
    let source = "class Host { class Base {} static class Holder { Host this$0; } class Create extends Holder { Object value = new Base(); } class Qualified extends Holder { Object f(Host other) { return other.new Base(); } } class Implicit extends Holder { class Deep extends Base {} } class Explicit extends Holder { class Deep extends Base { Deep() { super(); } } } class QualifiedSuper extends Holder { class Deep extends Base { Deep(Host other) { other.super(); } } } }";
    assert_conflicts(
        source,
        &[OBJECT],
        27,
        &[
            ("class Create", "this$0", "Host.Holder"),
            ("class Implicit", "this$0", "Host.Holder"),
            ("class Explicit", "this$0", "Host.Holder"),
        ],
    );
}

#[test]
fn early_constructor_body_classes_skip_the_instance_under_construction() {
    let source = "class Host { int value; static class Holder { Host this$0; Holder(Object ignored) {} } class SuperArg extends Holder { SuperArg() { super(new Object() { int read() { return value; } }); } } class Prologue extends Holder { Prologue() { class Local { int read() { return value; } } super(new Local()); } } }";
    assert_conflicts(source, &[OBJECT], 27, &[]);
}

#[test]
fn synthetic_conflict_reads_classfile_private_fields_by_erasure() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source = "package p; class Host { int value; class Inner extends Holder { int f() { return value; } } class Quiet extends Holder {} }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    let holder = |field: ClassMemberSpec| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "p/Holder",
            fields: &[field],
            ..Default::default()
        })
    };
    let field = || ClassMemberSpec {
        name: "this$0",
        descriptor: "Lp/Host;",
        access_flags: 0x0002,
        ..Default::default()
    };
    let bytes = holder(field());
    install_class_archive(&mut db, "holder", &[("p/Holder.class", &bytes)]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Inner").unwrap()
    );
    assert_eq!(
        found[0].args.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
        ["this$0", "p.Holder"]
    );

    let bytes = holder(ClassMemberSpec {
        descriptor: "I",
        ..field()
    });
    install_class_archive(&mut db, "holder", &[("p/Holder.class", &bytes)]);
    assert!(file_check(&db, file, "SyntheticNameConflictCheck").is_empty());
}

#[test]
fn local_user_members_named_this_dollar_advance_suffix_and_clash_with_local_superclass() {
    let source = r#"
        class Host {
            int value;
            void f() {
                class LocalParent {
                    Host this$0$$$;
                }
                class LocalChild extends LocalParent {
                    int this$0;
                    void this$0$() {}
                    class this$0$$ {}
                    int read() { return value; }
                }
            }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, DiagnosticKind::SyntheticNameConflict);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class LocalChild").unwrap()
    );
    assert_eq!(found[0].args[0], "this$0$$$");
}

#[test]
fn qualified_super_constructor_references_and_anonymous_inner_creations_retain_enclosing_fields() {
    let supplier = "package java.util.function; public interface Supplier<T> { T get(); }";
    let source = r#"
        import java.util.function.Supplier;
        interface Greet { default int hi() { return 1; } }
        class Host implements Greet {
            class Item { Item() {} }
            static class Holder { Host this$0; }
            class ViaSuper extends Holder {
                int f() { return Host.super.hi(); }
            }
            class ViaCtorRef extends Holder {
                Supplier<Item> f() { return Item::new; }
            }
            class ViaAnonInner extends Holder {
                Object f() { return new Item() {}; }
            }
            class ViaQualifiedAnon extends Holder {
                Object f(Host other) { return other.new Item() {}; }
            }
        }
    "#;
    assert_conflicts(
        source,
        &[OBJECT, supplier],
        27,
        &[
            ("class ViaSuper", "this$0", "Host.Holder"),
            ("class ViaCtorRef", "this$0", "Host.Holder"),
            ("class ViaAnonInner", "this$0", "Host.Holder"),
        ],
    );
}

#[test]
fn cross_package_inheritance_breaks_package_private_access_and_forces_outer_receiver_capture() {
    use vlie_core::Language;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    db.add_java(OBJECT);
    db.add_file_at(
        "src/b/Mid.java",
        "package b; public class Mid extends a.Top {}",
        Language::Java,
    );
    let top_source = r#"
        package a;
        public class Top {
            int pkg;
            static class Holder { Top this$0; }
            class CrossClash extends Holder {
                class LostChild extends b.Mid {
                    int read() { return pkg; }
                }
            }
        }
    "#;
    let (file, _) = db.add_file_at("src/a/Top.java", top_source, Language::Java);
    db.seal_workspace();
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        top_source.find("class CrossClash").unwrap()
    );
    assert_eq!(
        found[0].args.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
        ["this$0", "a.Top.Holder"]
    );
}
