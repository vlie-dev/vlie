// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::raw_types::RawTypeUseCheck;
use vlie_diagnostics::DiagnosticKind::RawTypeUse;

use crate::{expect, run, selected_text};

#[test]
fn raw_types_are_distinguished_from_parameterized_and_unresolved_types() {
    let source = "class Box<T> {} class C { Box raw; Box<C> typed; Box<?> any; Missing unknown; }";
    let found = run(RawTypeUseCheck, source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, RawTypeUse);
    assert_eq!(found[0].args[0], "Box");
    assert_eq!(selected_text(source, &found[0]), "Box");
}

#[test]
fn written_raw_class_literals_casts_and_instanceof_are_exempt() {
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Object literal = Box.class; void m(Object o) { Object c = (Box) o; boolean b = o instanceof Box; } }",
        &[],
    );
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { boolean m(Object o) { return o instanceof Box b; } }",
        &[RawTypeUse],
    );
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Box[] a; }",
        &[RawTypeUse],
    );
}

#[test]
fn raw_outer_classes_affect_nonstatic_members_only() {
    expect(
        RawTypeUseCheck,
        "class Outer<T> { class Member {} static class Static {} } class C { Outer.Member raw; Outer.Static ordinary; Outer<C>.Member parameterized; }",
        &[RawTypeUse],
    );
}

#[test]
fn class_literal_type_argument_exception_applies_only_to_outermost_class() {
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Class<Box> literal; }",
        &[],
    );
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Box<Class<Box>> nested; }",
        &[RawTypeUse],
    );
}

#[test]
fn raw_type_use_reports_qualified_dot_and_full_class_identity() {
    let mut db = crate::database();
    db.add_java("package p; public class Box<T> {}");
    let source = "package q; class C { p.Box raw; p.Box<C> parameterized; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]);
    crate::assert_kinds(&found, &[RawTypeUse], source);
    assert_eq!(selected_text(source, &found[0]), ".");
    assert_eq!(found[0].args[0], "p.Box");
}

#[test]
fn raw_type_arguments_inside_exempt_casts_remain_independent_uses() {
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class Holder<T> {} class C { Object convert(Object x) { return (Box<Holder>) x; } }",
        &[RawTypeUse],
    );
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Object convert(Object x) { return (Box[]) x; } }",
        &[],
    );
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Object ctor = Box[]::new; }",
        &[],
    );
}

#[test]
fn raw_member_uses_with_parameterized_enclosing_instance_are_exempt() {
    expect(
        RawTypeUseCheck,
        "class Outer<T> { class Member {} Member implicit; class Nested<U> {} } class C { Outer<C>.Member good; Outer<C>.Nested<C> other; }",
        &[],
    );
    expect(
        RawTypeUseCheck,
        "class Outer<T> { class Member {} } class C extends Outer<C> { Member good; }",
        &[],
    );
}

#[test]
fn raw_type_lint_reacts_to_config_and_type_parameter_edits() {
    let mut db = crate::database();
    let (box_decl, _) = db.add_java("class Box<T> {}");
    let source = "class C { Box value; }";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, RawTypeUseCheck, &[]).is_empty());
    let finding = crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]);
    crate::assert_kinds(&finding, &[RawTypeUse], source);
    db.set_file_text(box_decl, "class Box {}");
    assert!(crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]).is_empty());
}

#[test]
fn binary_generic_type_parameter_and_enclosing_instance_facts_control_rawness() {
    use vlie_test_mocks::{ClassFileSpec, InnerClassSpec, class_file_bytes, install_class_archive};

    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Box",
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        inner_classes: &[
            InnerClassSpec {
                internal_name: "p/Box$Member",
                outer_internal: Some("p/Box"),
                inner_simple: Some("Member"),
                access_flags: 0x0001,
            },
            InnerClassSpec {
                internal_name: "p/Box$Static",
                outer_internal: Some("p/Box"),
                inner_simple: Some("Static"),
                access_flags: 0x0009,
            },
        ],
        ..Default::default()
    });
    let member = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Box$Member",
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Box$Member",
            outer_internal: Some("p/Box"),
            inner_simple: Some("Member"),
            access_flags: 0x0001,
        }],
        ..Default::default()
    });
    let static_member = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Box$Static",
        inner_classes: &[InnerClassSpec {
            internal_name: "p/Box$Static",
            outer_internal: Some("p/Box"),
            inner_simple: Some("Static"),
            access_flags: 0x0009,
        }],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "raw-generic",
        &[
            ("p/Box.class", &outer),
            ("p/Box$Member.class", &member),
            ("p/Box$Static.class", &static_member),
        ],
    );
    let source = "class C { p.Box raw; p.Box<C> typed; p.Box.Member nestedRaw; p.Box<C>.Member nestedTyped; p.Box.Static staticMember; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]);
    crate::assert_kinds(&found, &[RawTypeUse, RawTypeUse], source);
    assert_eq!(found[0].args[0], "p.Box");
    assert_eq!(found[1].args[0], "p.Box.Member");
}

#[test]
fn javac_rawtypes_flag_and_explicit_disable_control_raw_lint() {
    use std::sync::Arc;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    let mut db = crate::database();
    let source = "class C<T> {} class Use { C raw; }";
    let (file, _) = db.add_java(source);
    for (flag, expected) in [
        ("-Xlint:rawtypes", &[RawTypeUse][..]),
        ("-Xlint:-rawtypes", &[]),
    ] {
        let options = CompilerOptions::new(
            db.db(),
            Default::default(),
            Default::default(),
            Arc::new(JavacOptions::parse(&[flag.into()])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        let found = crate::check_file(&mut db, file, RawTypeUseCheck, &[]);
        crate::assert_kinds(&found, expected, source);
    }
}

#[test]
fn raw_types_in_generic_declaration_signatures_keep_each_written_position() {
    let source = "class Box<T> {} class C<T extends Box> extends Box { Box field; Box method(Box p) { Box local = p; return local; } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 6], source);
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["Box"; 6]
    );
    assert!(found.iter().all(|d| d.args[0] == "Box"));
}

#[test]
fn raw_type_warnings_stay_scoped_to_the_actual_generic_member_type() {
    let source = "class Outer<T> { class Inner<U> {} class Plain {} static class Static<V> {} } class C { Outer<C>.Inner raw; Outer<C>.Inner<C> typed; Outer.Static memberRaw; Outer.Static<C> memberTyped; Outer<C>.Plain plain; Outer.Plain rawOwner; }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Outer.Inner", "Outer.Static", "Outer.Plain"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["."; 3]
    );
}

#[test]
fn raw_local_classes_use_lexical_identity_and_their_own_type_parameters() {
    let source = "class Box<T> {} class Local {} class C { void f(int n) { class Local<T> {} Local raw = null; Local<C> typed = null; Local[] rawArray = null; class Box {} Box shadow = null; } void inSwitch(int n) { switch (n) { case 0: Local outerBefore = null; class Local<T> { class Inner<U> {} } Local switchRaw = null; Local<C>.Inner switchMemberRaw = null; Local<C> switchTyped = null; break; default: Local outerAfter = null; break; } } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 4], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Local", "Local", "Local", "Local.Inner"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["Local", "Local", "Local", "."]
    );
}

#[test]
fn local_member_rawness_follows_the_qualifying_instance_type() {
    let source = "class C { void f() { class Local<T> { class Member {} static class Static {} class Generic<U> {} Member implicit; } Local.Member rawMember = null; Local<C>.Member typedMember = null; Local.Static staticMember = null; Local<C>.Generic rawGeneric = null; Local<C>.Generic<C> typedGeneric = null; } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Local.Member", "Local.Generic"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        [".", "."]
    );
}

#[test]
fn inherited_raw_members_respect_the_local_subclasses_supertype_arguments() {
    let source = "class Box<T> { class Member {} } class C { void f() { class Raw extends Box { Member rawMember; } class Typed extends Box<C> { Member typedMember; } class Box {} Box shadow = null; } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Box", "Box.Member"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["Box", "Member"]
    );
}

#[test]
fn raw_local_type_lint_exempts_casts_class_literals_and_outermost_class_arguments() {
    let source = "class C { void f(Object obj) { class Local<T> {} Local raw; Class<Local> literal; Object type = Local.class; Object cast = (Local) obj; boolean test = obj instanceof Local; boolean pattern = obj instanceof Local value; Object made = new Local(); } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 3], source);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("Local raw").unwrap(),
            source.find("Local value").unwrap(),
            source.find("Local();").unwrap()
        ]
    );
    assert!(found.iter().all(|d| d.args[0] == "Local"));
}

#[test]
fn qualification_through_a_local_subclass_preserves_raw_or_parameterized_supertype() {
    let source = "class Box<T> { class Member {} } class C { void f() { class Raw extends Box {} class Typed extends Box<C> {} Raw.Member raw; Typed.Member typed; } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Box", "Box.Member"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d))
            .collect::<Vec<_>>(),
        ["Box", "."]
    );
}

#[test]
fn qualified_nested_enum_type_rawness_uses_the_declared_generic_parameter() {
    let source = "enum E { ONE; static class java { static class lang { static class String<T> {} } } java.lang.String raw; java.lang.String<E> typed; }";
    let found = run(RawTypeUseCheck, source);
    crate::assert_kinds(&found, &[RawTypeUse], source);
    assert_eq!(found[0].args[0], "E.java.lang.String");
}

#[test]
fn raw_type_lint_revalidates_when_binary_generic_signature_is_removed() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let mut db = crate::database();
    let source = "class C { p.Box value; }";
    let (file, _) = db.add_java(source);
    for (signature, expected) in [
        (
            Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            &[RawTypeUse][..],
        ),
        (None, &[][..]),
        (
            Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            &[RawTypeUse][..],
        ),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Box",
            signature,
            ..Default::default()
        });
        install_class_archive(&mut db, "raw-edit", &[("p/Box.class", &bytes)]);
        crate::assert_kinds(
            &crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]),
            expected,
            source,
        );
    }
}

#[test]
fn outermost_class_array_arguments_are_exempt_while_wildcard_bounds_and_call_arguments_warn() {
    expect(
        RawTypeUseCheck,
        "class Box<T> {} class C { Class<Box[]> arrayArg; }",
        &[],
    );
    let source = "class Box<T> {} class C { Class<? extends Box> wild; Box<? extends Class<Box>> nestedWild; <U> void g() {} void f() { this.<Box>g(); } }";
    let mut found = run(RawTypeUseCheck, source).to_vec();
    found.sort_by_key(|d| d.range.start());
    crate::assert_kinds(&found, &[RawTypeUse; 3], source);
    assert!(found.iter().all(|d| d.args[0] == "Box"));
}

#[test]
fn permits_clauses_record_patterns_imports_and_annotated_expressions_are_exempt() {
    let mut db = crate::database();
    db.add_file_at(
        "p/Box.java",
        "package p; public class Box<T> {}",
        vlie_salsa::Language::Java,
    );
    let source = "import p.Box; @interface Mark {} sealed interface Shape<T> permits Item {} record Item<T>(T value) implements Shape<T> {} class Use { Object a = @Mark Box.class; Object b = @Mark Box[]::new; void test(Object o) { if (o instanceof Item(var v)) {} } Object nested = Box<Item>.class; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]);
    crate::assert_kinds(&found, &[RawTypeUse], source);
    assert_eq!(found[0].args[0], "Item");
    assert_eq!(selected_text(source, &found[0]), "Item");
}

#[test]
fn default_package_nested_and_disabled_visitor_preserve_qualified_names_and_gating() {
    use vlie_analysis_semantic_context::semantic::SemanticCheck;

    assert_eq!(RawTypeUseCheck.name(), "RawTypeUseCheck");
    assert_eq!(RawTypeUseCheck.codes(), &[RawTypeUse]);

    let mut db = crate::database();
    let source = "class Outer { static class Inner<T> {} } class Use { Outer.Inner field; }";
    let (file, _) = db.add_java(source);
    crate::check_disabled_visitor(&mut db, file, &RawTypeUseCheck);

    let found = crate::check_file(&mut db, file, RawTypeUseCheck, &[RawTypeUse]);
    crate::assert_kinds(&found, &[RawTypeUse], source);
    assert_eq!(selected_text(source, &found[0]), ".");
    assert_eq!(found[0].args[0], "Outer.Inner");
}
