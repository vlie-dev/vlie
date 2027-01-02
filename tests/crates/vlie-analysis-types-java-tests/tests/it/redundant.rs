// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::redundant::PotentialLambdaCheck;
use vlie_diagnostics::DiagnosticKind::AnonymousClassCouldBeLambda;

use crate::{expect, run, selected_text};

#[test]
fn only_functional_interface_implementation_is_a_lambda_candidate() {
    let source = "interface Action { void run(); } class C { Action x = new Action() { public void run() {} }; }";
    let found = run(PotentialLambdaCheck, source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, AnonymousClassCouldBeLambda);
    assert_eq!(found[0].args[0], "Action");
    assert_eq!(
        selected_text(source, &found[0]).trim(),
        "{ public void run() {} }"
    );
    expect(
        PotentialLambdaCheck,
        "abstract class Action { abstract void run(); } class C { Action x = new Action() { public void run() {} }; }",
        &[],
    );
    expect(
        PotentialLambdaCheck,
        "interface Action { void run(); void other(); } class C { Action x = new Action() { public void run() {} }; }",
        &[],
    );
    expect(
        PotentialLambdaCheck,
        "class C { Missing x = new Missing() { public void run() {} }; }",
        &[],
    );
}

#[test]
fn extra_members_or_receiver_uses_prevent_lambda_replacement() {
    for body in [
        "public void run() {} int field;",
        "public void run() {} void helper() {}",
        "public void run() { this.run(); }",
        "public void run() { super.toString(); }",
        "public <T> void run() {}",
        "",
    ] {
        let source = format!(
            "interface Action {{ void run(); }} class C {{ Action x = new Action() {{ {body} }}; }}"
        );
        expect(PotentialLambdaCheck, &source, &[]);
    }
}

#[test]
fn inherited_sam_is_a_candidate_but_explicit_constructor_type_arguments_are_not() {
    let source = "interface Action { void run(); } interface Child extends Action {} class C { Child a = new Child() { public void run() {} }; }";
    let found = run(PotentialLambdaCheck, source);
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda], source);
    assert_eq!(found[0].args[0], "Child");
    expect(
        PotentialLambdaCheck,
        "interface Action { void run(); } class C { Action a = new <C> Action() { public void run() {} }; }",
        &[],
    );
}

#[test]
fn potential_lambda_warning_reacts_to_lint_and_sam_edit() {
    let mut db = crate::database();
    let (action, _) = db.add_java("interface Action { void run(); }");
    let source = "class C { Action a = new Action() { public void run() {} }; }";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, PotentialLambdaCheck, &[]).is_empty());
    let initial = crate::check_file(
        &mut db,
        file,
        PotentialLambdaCheck,
        &[AnonymousClassCouldBeLambda],
    );
    crate::assert_kinds(&initial, &[AnonymousClassCouldBeLambda], source);
    db.set_file_text(action, "interface Action { void run(); void more(); }");
    assert!(
        crate::check_file(
            &mut db,
            file,
            PotentialLambdaCheck,
            &[AnonymousClassCouldBeLambda]
        )
        .is_empty()
    );
}

#[test]
fn functional_interface_metadata_from_binary_library_allows_lambda_replacement() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let sam = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Action",
        access_flags: 0x0601,
        methods: &[ClassMemberSpec {
            name: "run",
            descriptor: "()V",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let unrelated = class_file_bytes(&ClassFileSpec {
        internal_name: "p/NotSam",
        access_flags: 0x0601,
        methods: &[
            ClassMemberSpec {
                name: "run",
                descriptor: "()V",
                access_flags: 0x0401,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "stop",
                descriptor: "()V",
                access_flags: 0x0401,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "functional",
        &[("p/Action.class", &sam), ("p/NotSam.class", &unrelated)],
    );
    let source = "class C { p.Action action = new p.Action() { public void run() {} }; p.NotSam other = new p.NotSam() { public void run() {} }; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        PotentialLambdaCheck,
        &[AnonymousClassCouldBeLambda],
    );
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda], source);
    assert_eq!(found[0].args[0], "Action");
}

#[test]
fn javac_hidden_find_lambda_option_enables_the_redundant_anonymous_class_warning() {
    use std::sync::Arc;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    let mut db = crate::database();
    let source = "interface Action { void run(); } class C { Action x = new Action() { public void run() {} }; }";
    let (file, _) = db.add_java(source);
    for (args, expected) in [
        (
            vec!["-XDfind=lambda".into()],
            &[AnonymousClassCouldBeLambda][..],
        ),
        (Vec::new(), &[]),
    ] {
        let options = CompilerOptions::new(
            db.db(),
            Default::default(),
            Default::default(),
            Arc::new(JavacOptions::parse(&args)),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        crate::assert_kinds(
            &crate::check_file(&mut db, file, PotentialLambdaCheck, &[]),
            expected,
            source,
        );
    }
}

#[test]
fn local_functional_interface_and_inherited_sam_are_lambda_candidates() {
    let source = "class Host { void f() { interface Local { void run(); } interface Child extends Local { boolean equals(Object other); } interface Several { void run(); void stop(); } Local a = new Local() { public void run() {} }; Child b = new Child() { public void run() {} }; Several c = new Several() { public void run() {} }; } }";
    let found = run(PotentialLambdaCheck, source);
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Local", "Child"]
    );
}

#[test]
fn local_functional_interface_lambda_warning_recomputes_after_default_method_edit() {
    let source = "class Host { void f() { interface Local { void run(); default void stop() {} } Local a = new Local() { public void run() {} }; } }";
    let mut db = crate::database();
    let (file, _) = db.add_java(source);
    let initial = crate::check_file(
        &mut db,
        file,
        PotentialLambdaCheck,
        &[AnonymousClassCouldBeLambda],
    );
    crate::assert_kinds(&initial, &[AnonymousClassCouldBeLambda], source);
    db.set_file_text(
        file,
        &source.replace("default void stop() {}", "void stop();"),
    );
    assert!(
        crate::check_file(
            &mut db,
            file,
            PotentialLambdaCheck,
            &[AnonymousClassCouldBeLambda]
        )
        .is_empty()
    );
}

#[test]
fn local_default_methods_remove_inherited_abstracts_before_lambda_classification() {
    let source = "class Host { void f() { interface Parent { void run(); void stop(); } interface Child extends Parent { default void stop() {} } Child task = new Child() { public void run() {} }; } }";
    let found = run(PotentialLambdaCheck, source);
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda], source);
    assert_eq!(found[0].args[0], "Child");
}

#[test]
fn generic_sam_erased_override_is_not_convertible_to_a_lambda() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    expect(
        PotentialLambdaCheck,
        "interface GenericSam { <T> void accept(T value); } class C { GenericSam s = new GenericSam() { public void accept(Object value) {} }; }",
        &[],
    );
    expect(
        PotentialLambdaCheck,
        "interface P { void accept(String s); } interface F extends P { default void accept(String s) {} <T> void accept(T v); } class C { F f = new F() { public void accept(Object v) {} }; }",
        &[],
    );
    expect(
        PotentialLambdaCheck,
        "interface GenericSam { <T> void accept(T value); } interface NongenericSub extends GenericSam { void accept(Object value); } class C { NongenericSub s = new NongenericSub() { public void accept(Object value) {} }; }",
        &[AnonymousClassCouldBeLambda],
    );

    let binary_generic_sam = class_file_bytes(&ClassFileSpec {
        internal_name: "p/GenericSam",
        access_flags: 0x0601,
        methods: &[ClassMemberSpec {
            name: "accept",
            descriptor: "(Ljava/lang/Object;)V",
            signature: Some("<T:Ljava/lang/Object;>(TT;)V"),
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "generic-sam",
        &[("p/GenericSam.class", &binary_generic_sam)],
    );
    let source =
        "class C { p.GenericSam s = new p.GenericSam() { public void accept(Object value) {} }; }";
    let (file, _) = db.add_java(source);
    assert!(
        crate::check_file(
            &mut db,
            file,
            PotentialLambdaCheck,
            &[AnonymousClassCouldBeLambda]
        )
        .is_empty()
    );
}

#[test]
fn unqualified_recursive_and_inherited_default_or_object_calls_prevent_lambda_replacement() {
    use vlie_salsa::Language;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    db.add_file_at(
        "java/lang/Object.java",
        "package java.lang; public class Object { public int hashCode() { return 0; } public boolean equals(Object o) { return false; } protected Object clone() { return this; } }",
        Language::Java,
    );
    let source = "interface Action { int CONST = 1; void run(); default void helper() {} } class C { void outerHelper() {} void runOther(Action other) { Action rec = new Action() { public void run() { if (false) run(); } }; Action qualifiedSelf = new Action() { public void run() { if (false) this.run(); } }; Action def = new Action() { public void run() { helper(); } }; Action obj = new Action() { public void run() { hashCode(); } }; Action prot = new Action() { public void run() { clone(); } }; Action nestedAnonHelper = new Action() { public void run() { class Local { void go() { helper(); } } } }; Action usesConst = new Action() { public void run() { int x = CONST; } }; Action ok = new Action() { public void run() { outerHelper(); other.run(); class Local { void run() {} void helper() {} void go() { run(); helper(); clone(); } } } }; } }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        PotentialLambdaCheck,
        &[AnonymousClassCouldBeLambda],
    );
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda], source);
    assert_eq!(
        usize::from(found[0].range.start()),
        source
            .rfind(" { public void run() { outerHelper()")
            .unwrap()
    );
}

#[test]
fn constructor_arguments_enclosing_qualifiers_and_non_sam_body_members_disqualify_anonymous_classes()
 {
    for snippet in [
        "Action x = new Action(1) { public void run() {} };",
        "int plain = 0; Object nonAnon = new Object();",
        "Action x = new Action() { int onlyField; };",
        "Action x = new Action() { { } };",
        "Action x = new Action() { class Nested {} };",
        "Action x = new Action() { public void wrongName() {} };",
        "Action x = new Action() { public void run(int extra) {} };",
        "Action x = new Action() { static void run() {} };",
        "Action x = new Action() { private void run() {} };",
        "Action x = new Action() { public void run(); };",
        "Object broken = new () { public void run() {} };",
    ] {
        let source = format!("interface Action {{ void run(); }} class C {{ {snippet} }}");
        expect(PotentialLambdaCheck, &source, &[]);
    }

    expect(
        PotentialLambdaCheck,
        "class Outer { interface Action { void run(); } } class C { void f(Outer o) { Object x = o.new Action() { public void run() {} }; } }",
        &[],
    );
    expect(
        PotentialLambdaCheck,
        "interface Action { void run(); boolean equals(Object o); } class C { Action x = new Action() { public boolean equals(Object o) { return true; } }; }",
        &[],
    );
}

#[test]
fn marker_interfaces_and_find_all_minus_lambda_compiler_options_control_warning() {
    use std::sync::Arc;
    use vlie_analysis_semantic_context::semantic::SemanticCheck;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    assert_eq!(PotentialLambdaCheck.name(), "PotentialLambdaCheck");
    assert_eq!(PotentialLambdaCheck.codes(), &[AnonymousClassCouldBeLambda]);

    expect(
        PotentialLambdaCheck,
        "interface Marker {} class C { Marker m = new Marker() { public void run() {} }; }",
        &[],
    );

    let mut db = crate::database();
    let source = "interface Action { void run(); } class C { Action x = new Action() { public void run() {} }; }";
    let (file, _) = db.add_java(source);
    crate::check_disabled_visitor(&mut db, file, &PotentialLambdaCheck);

    for (flag, expected) in [
        ("-XDfind=all", &[AnonymousClassCouldBeLambda][..]),
        ("-XDfind=all,-lambda", &[]),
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
        crate::assert_kinds(
            &crate::check_file(&mut db, file, PotentialLambdaCheck, &[]),
            expected,
            source,
        );
    }
}

#[test]
fn qualified_super_this_shadowed_locals_and_nested_private_methods_follow_jls_target_class() {
    use vlie_salsa::Language;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    db.add_file_at(
        "java/lang/Object.java",
        "package java.lang; public class Object { public String toString() { return \"\"; } protected Object clone() { return this; } }",
        Language::Java,
    );
    let source = concat!(
        "interface A { int CONST = 1; void run(); default void h() {} static void inInterface() { A selfSuper = new A() { public void run() { A.super.h(); } }; } } ",
        "class Base { void m() {} } ",
        "class Outer extends Base { void m() {} void test() { ",
        "A directIfaceSuper = new A() { public void run() { A.super.h(); } }; ",
        "A outerSuper = new A() { public void run() { Outer.super.m(); } }; ",
        "A outerThis = new A() { public void run() { Outer.this.m(); } }; ",
        "A nestedSubIfaceSuper = new A() { public void run() { class SubA implements A { public void run() { A.super.h(); SubA.super.toString(); class Deep { void go() { SubA.this.run(); SubA.super.toString(); } } } } } }; ",
        "A shadowedLocalConst = new A() { public void run() { int CONST = 2; int x = CONST; class Inner { int y = CONST; } } }; ",
        "A nestedPrivateH = new A() { public void run() { class Local { private void h() {} void go() { h(); } } } }; ",
        "int CONST = 9; A outerLocalShadowedByIface = new A() { public void run() { int x = CONST; } }; ",
        "} }",
    );
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        PotentialLambdaCheck,
        &[AnonymousClassCouldBeLambda],
    );
    crate::assert_kinds(&found, &[AnonymousClassCouldBeLambda; 5], source);
    let expected_starts = [
        source.find("Outer.super.m()").unwrap(),
        source.find("Outer.this.m()").unwrap(),
        source.find("class SubA implements A").unwrap(),
        source.find("int CONST = 2;").unwrap(),
        source.find("private void h()").unwrap(),
    ];
    for (diag, marker) in found.iter().zip(expected_starts) {
        assert!(
            usize::from(diag.range.start()) < marker && marker < usize::from(diag.range.end()),
            "expected diagnostic {:?} to cover offset {marker}",
            diag.range
        );
    }
}
