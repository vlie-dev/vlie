// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checked::exception_db;
use crate::support::{assert_kinds, cases, run};
use vlie_analysis_declarations_java::generics::*;
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn arity_distinguishes_raw_diamond_missing_and_incorrect_arguments() {
    cases(
        GenericsArityCheck,
        &[
            ("class Box<T> {} class A { Box<A> value; }", &[]),
            ("class Box<T> {} class A { Box value; }", &[]),
            (
                "class Box<T> {} class A { Box<A,A> value; }",
                &[K::WrongNumberOfTypeArguments],
            ),
            ("class A { A<A> value; }", &[K::TypeDoesNotTakeParameters]),
            ("class A { Missing<A> value; }", &[]),
            (
                "class Box<T> {} class A { Box<A> value = new Box<>(); }",
                &[],
            ),
        ],
    );
}

#[test]
fn type_variable_must_be_the_only_bound() {
    cases(
        MalformedBoundsCheck,
        &[
            (
                "interface I {} class A<T, U extends T & I> {}",
                &[K::MalformedTypeParameterBounds],
            ),
            ("interface I {} class A<T, U extends T> {}", &[]),
            (
                "interface I {} interface J {} class A<T extends I & J> {}",
                &[],
            ),
            ("class A<T> {}", &[]),
        ],
    );
}

#[test]
fn array_creation_requires_reifiable_element_type() {
    cases(
        GenericArrayCreationCheck,
        &[
            (
                "class Box<T> {} class A { Object f() { return new Box<A>[1]; } }",
                &[K::GenericArrayCreation],
            ),
            (
                "class Box<T> {} class A { Object f() { return new Box<?>[1]; } }",
                &[],
            ),
            (
                "class Box<T> {} class A { Object f() { return new Box<? extends A>[1]; } }",
                &[K::GenericArrayCreation],
            ),
            (
                "class A<T> { Object f() { return new T[1]; } }",
                &[K::GenericArrayCreation],
            ),
            ("class A { Object f() { return new A[1]; } }", &[]),
            ("class A { Object f() { return new int[1]; } }", &[]),
        ],
    );
}

#[test]
fn creation_form_rejects_constructor_type_arguments_on_arrays_and_diamond() {
    cases(
        CreationFormCheck,
        &[
            (
                "class A { Object f() { return new <A> A[1]; } }",
                &[K::CannotCreateArrayWithTypeArguments],
            ),
            (
                "class Box<T> {} class A { Object f() { return new <A> Box<>(); } }",
                &[K::DiamondInferenceFailure],
            ),
            (
                "class Box<T> {} class A { Object f() { return new Box<>(); } }",
                &[],
            ),
            ("class A { Object f() { return new A[1]; } }", &[]),
        ],
    );
}

#[test]
fn a_type_variable_has_no_class_literal() {
    cases(
        SelectFromTypeVarCheck,
        &[
            (
                "class A<T> { Object f() { return T.class; } }",
                &[K::CannotSelectFromTypeVariable],
            ),
            ("class A<T> { Object f() { return A.class; } }", &[]),
            ("class A<T> { T field; }", &[]),
        ],
    );
}

#[test]
fn type_arguments_cannot_be_primitive_or_parameterize_a_variable() {
    cases(
        TypeFormCheck,
        &[
            ("class A<T> { A<int> value; }", &[K::PrimitiveTypeArgument]),
            ("class A<T> { A<int[]> value; }", &[]),
            (
                "class A<T> { T<A> value; }",
                &[K::TypeVariableWithTypeArguments],
            ),
            ("class A<T> { A<?> value; }", &[]),
            ("class A<T> { T value; }", &[]),
        ],
    );
}

#[test]
fn throwable_descendants_cannot_declare_type_parameters() {
    for (source, expected) in [
        (
            "class A<T> extends Exception {}",
            &[K::GenericThrowable][..],
        ),
        (
            "class B extends Exception {} class A<T> extends B {}",
            &[K::GenericThrowable][..],
        ),
        ("class A extends Exception {}", &[][..]),
        ("class A<T> {}", &[][..]),
    ] {
        let (db, file) = exception_db(source);
        assert_kinds(&run(&db, file, GenericThrowableCheck), expected, source);
    }
}

#[test]
fn static_member_type_cannot_select_from_parameterized_owner() {
    cases(
        NestedTypeSelectionCheck,
        &[
            (
                "class Outer<T> { static class Inner {} } class A { Outer<A>.Inner value; }",
                &[K::StaticClassFromParameterizedType],
            ),
            (
                "class Outer<T> { static class Inner {} } class A { Outer.Inner value; }",
                &[],
            ),
            (
                "class Outer<T> { class Inner<U> {} } class A { Outer.Inner<A> value; }",
                &[K::ImproperlyFormedType],
            ),
            (
                "class Outer<T> { class Inner<U> {} } class A { Outer<A>.Inner<A> value; }",
                &[],
            ),
            (
                "interface Outer<T> { class Inner<U> {} } class A { Outer<A>.Inner<A> value; }",
                &[K::StaticClassFromParameterizedType],
            ),
            (
                "interface Outer<T> { class Inner<U> {} } class A { Outer.Inner<A> value; }",
                &[],
            ),
        ],
    );
}

#[test]
fn bounds_are_checked_against_aligned_resolved_arguments() {
    cases(
        TypeArgBoundsCheck,
        &[
            (
                "class Base {} class Box<T extends Base> {} class A { Box<A> value; }",
                &[K::TypeArgumentNotWithinBounds],
            ),
            (
                "class Base {} class Sub extends Base {} class Box<T extends Base> {} class A { Box<Sub> value; }",
                &[],
            ),
            (
                "class Base {} class Box<T extends Base> {} class A { Box<Missing> value; }",
                &[],
            ),
            (
                "class Base {} class Box<T extends Base> {} class A { Box<A,A> value; }",
                &[],
            ),
            (
                "class Box<T extends Missing> {} class A { Box<A> value; }",
                &[],
            ),
        ],
    );
}

#[test]
fn nested_selection_checks_every_qualified_segment() {
    let source = "package p; class O<T> { class M<U> { static class Z {} class I<V> {} } static class S { class I {} } } class Q { p.O<Q>.S a; O<Q>.M<Q>.Z b; O<Q>.S.I c; O<Q>.M.I<Q> d; O.M<Q>.I<Q> e; O<Q>.M<Q>.I f; O<Q>.M<Q>.I<Q> ok; O.S.I plain; }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let diagnostics = run(&db, file, NestedTypeSelectionCheck);
    let mut found = diagnostics
        .iter()
        .map(|d| (crate::support::diagnostic_text(source, d).trim(), d.kind))
        .collect::<Vec<_>>();
    found.sort_unstable_by_key(|(text, _)| *text);
    assert_eq!(
        found,
        [
            ("O.M<Q>", K::ImproperlyFormedType),
            ("O<Q>.M", K::ImproperlyFormedType),
            ("O<Q>.M.I<Q>", K::ImproperlyFormedType),
            ("O<Q>.M<Q>.I", K::ImproperlyFormedType),
            ("O<Q>.M<Q>.Z", K::StaticClassFromParameterizedType),
            ("O<Q>.S", K::StaticClassFromParameterizedType),
            ("p.O<Q>.S", K::StaticClassFromParameterizedType),
        ]
    );
}

#[test]
fn inherited_member_selection_uses_the_declaring_outer_view() {
    let source = "class O<T> { class I<U> {} static class S {} } class Raw extends O {} class GenericRaw<T> extends O {} class Derived<T> extends O<T> {} class Fixed extends O<Q> {} class Q { Raw.I<Q> a; Derived<Q>.S b; Fixed.I c; Derived<Q>.I<Q> good; Fixed.I<Q> good2; Raw.I good3; GenericRaw<Q>.I<Q> d; GenericRaw<Q>.I e; }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let diagnostics = run(&db, file, NestedTypeSelectionCheck);
    assert_kinds(
        &diagnostics,
        &[
            K::ImproperlyFormedType,
            K::StaticClassFromParameterizedType,
            K::ImproperlyFormedType,
            K::ImproperlyFormedType,
        ],
        source,
    );
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        [
            "Raw.I<Q>",
            "Derived<Q>.S",
            "GenericRaw<Q>.I<Q>",
            "GenericRaw<Q>.I"
        ]
    );
}

#[test]
fn array_reifiability_includes_the_resolved_enclosing_instance_type() {
    let source = "class O<T> { class I {} class M<U> {} static class S {} } class Fixed extends O<A> {} class A { Object a = new O<A>.I[1]; Object b = new O<?>.I[1]; Object c = new O<A>.M<?>[1]; Object d = new O<?>.M<?>[1]; Object e = new O<? extends Object>.I[1]; Object f = new Fixed.I[1]; Object g = new O<A>.S[1]; Object h = new O<A>.M[1]; Object i = new Missing<A>[1]; }";
    let (db, file) = exception_db(source);
    let diagnostics = run(&db, file, GenericArrayCreationCheck);
    assert_kinds(&diagnostics, &[K::GenericArrayCreation; 3], source);
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["new O<A>.I[1]", "new O<A>.M<?>[1]", "new Fixed.I[1]"]
    );
}

#[test]
fn anonymous_interface_creation_has_neither_constructor_type_arguments_nor_values() {
    let source = "interface I<T> {} class C { Object a = new <C> I<C>() {}; Object b = new I<C>(1) {}; Object c = new <C> I<C>(2) {}; Object d = new I<C>() {}; Object e = new <C> C() {}; Object f = new Missing(3) {}; }";
    let (db, file) = exception_db(source);
    let diagnostics = run(&db, file, CreationFormCheck);
    assert_kinds(
        &diagnostics,
        &[
            K::AnonymousInterfaceWithTypeArguments,
            K::AnonymousInterfaceWithArguments,
            K::AnonymousInterfaceWithTypeArguments,
            K::AnonymousInterfaceWithArguments,
        ],
        source,
    );
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["<C>", "1", "<C>", "2"]
    );
}

#[test]
fn type_variable_selection_depends_on_bound_members_and_the_own_header() {
    cases(
        SelectFromTypeVarCheck,
        &[
            (
                "class B { static int field; static void call() {} static class Member {} } class Use<T extends B> { T.Member v; int f() { return T.field; } void g() { T.call(); } }",
                &[],
            ),
            (
                "class B { static class Member {} } class Parent<E> {} class Use<T extends B> extends Parent<T.Member> {}",
                &[K::CannotSelectFromTypeVariable],
            ),
            (
                "class B { static class Member {} } class Use<T extends B> { class Nested extends T.Member {} }",
                &[],
            ),
            (
                "class B {} class Use<T extends B> { void f() { T.absent(); } }",
                &[K::CannotSelectFromTypeVariable],
            ),
        ],
    );
}

#[test]
fn array_reifiability_respects_local_class_and_implicit_enclosing_type() {
    let source = "class O<T> { class Member {} Object f() { return new Member[1]; } } class A { Object f() { class Local<T> {} return new Local<A>[1]; } Object g() { class Local<T> {} return new Local<?>[1]; } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, GenericArrayCreationCheck);
    assert_kinds(&found, &[K::GenericArrayCreation; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["new Member[1]", "new Local<A>[1]"]
    );
}

#[test]
fn malformed_receiver_inner_arguments_belong_to_receiver_type_check() {
    cases(
        NestedTypeSelectionCheck,
        &[
            (
                "class O<T> { class I<U> { void m(O.I<U> this) {} void n(O<T>.I this) {} } }",
                &[],
            ),
            (
                "class O<T> { static class S { void m(O<S>.S this) {} } }",
                &[K::StaticClassFromParameterizedType],
            ),
            (
                "class O<T> { class I<U> { O.I<U> field; } }",
                &[K::ImproperlyFormedType],
            ),
        ],
    );
}

#[test]
fn classfile_and_local_type_parameter_bounds_follow_declared_classes() {
    use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};
    let source = "class Use { lib.Box<Use> bad; lib.Box<lib.Sub> good; void m() { class Local<T extends lib.Base> {} Local<Use> badLocal; Local<lib.Sub> goodLocal; class Nested { <Local> void f() { Local<Use> variable; } } } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/Base",
        ..Default::default()
    });
    let sub = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/Sub",
        super_internal: "lib/Base",
        ..Default::default()
    });
    let generic = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/Box",
        signature: Some("<T:Llib/Base;>Ljava/lang/Object;"),
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "bounds.jar",
        &[
            ("lib/Base.class", &base),
            ("lib/Sub.class", &sub),
            ("lib/Box.class", &generic),
        ],
    );
    let diagnostics = run(&db, file, TypeArgBoundsCheck);
    assert_kinds(&diagnostics, &[K::TypeArgumentNotWithinBounds; 2], source);
    for finding in diagnostics.iter() {
        assert_eq!(
            finding
                .args
                .iter()
                .map(|arg| arg.as_str())
                .collect::<Vec<_>>(),
            ["Use", "T", "Base"]
        );
        assert_eq!(
            crate::support::diagnostic_text(source, finding).trim(),
            "Use"
        );
    }
}

#[test]
fn each_declared_intersection_bound_must_hold_and_the_first_failed_bound_is_named() {
    let source = "class Base {} interface Marker {} interface Other {} class Good extends Base implements Marker, Other {} class NeedsMarker extends Base implements Other {} class NeedsOther extends Base implements Marker {} class Wrong {} class Box<T extends Base & Marker & Other> {} class C { Box<Good> good; Box<NeedsMarker> marker; Box<NeedsOther> other; Box<Wrong> wrong; }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, TypeArgBoundsCheck);
    assert_kinds(&found, &[K::TypeArgumentNotWithinBounds; 3], source);
    assert_eq!(
        found
            .iter()
            .map(|d| (
                crate::support::diagnostic_text(source, d).trim(),
                d.args[1].as_str(),
                d.args[2].as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("NeedsMarker", "T", "Marker"),
            ("NeedsOther", "T", "Other"),
            ("Wrong", "T", "Base")
        ]
    );
}

#[test]
fn changing_a_bound_invalidates_each_aligned_type_argument() {
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_java("class A {} class B extends A {} class C {}");
    let (library, _) = db.add_java("class Box<T extends A> {}");
    let source = "class Uses { Box<B> a; Box<C> b; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let first = run(&db, file, TypeArgBoundsCheck);
    assert_kinds(&first, &[K::TypeArgumentNotWithinBounds], source);
    assert_eq!(first[0].args[0], "C");
    db.set_file_text(library, "class Box<T extends C> {}");
    let next = run(&db, file, TypeArgBoundsCheck);
    assert_kinds(&next, &[K::TypeArgumentNotWithinBounds], source);
    assert_eq!(next[0].args[0], "B");
    assert_eq!(next[0].args[2], "C");
    db.set_file_text(library, "class Box<T> {}");
    assert!(run(&db, file, TypeArgBoundsCheck).is_empty());
}

#[test]
fn arity_uses_local_and_inherited_member_declaration_type_parameters() {
    let source = "class Base { class Member<T> {} } class C { void f() { class Local<T> extends Base { Member<C> correct; Member<C,C> wrongMember; } class Plain {} Local<C> correct; Local<C,C> wrongLocal; Plain<C> wrongPlain; } }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, GenericsArityCheck);
    assert_kinds(
        &found,
        &[
            K::WrongNumberOfTypeArguments,
            K::WrongNumberOfTypeArguments,
            K::TypeDoesNotTakeParameters,
        ],
        source,
    );
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["Member<C,C>", "Local<C,C>", "Plain<C>"]
    );
    assert_eq!(found[0].args[1], "1");
    assert_eq!(found[1].args[1], "1");
}

#[test]
fn local_member_parameterization_uses_its_declaring_outer_reference() {
    let source = "class C { void f() { class Local<T> { class Member<U> {} static class Static {} } Local<C>.Member raw; Local.Member<C> partial; Local<C>.Static badStatic; Local<C>.Member<C> typed; Local.Member rawBoth; Local.Static goodStatic; } }";
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, NestedTypeSelectionCheck);
    assert_kinds(
        &found,
        &[
            K::ImproperlyFormedType,
            K::ImproperlyFormedType,
            K::StaticClassFromParameterizedType,
        ],
        source,
    );
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["Local<C>.Member", "Local.Member<C>", "Local<C>.Static"]
    );
}

#[test]
fn arrays_of_local_members_include_the_parameterized_enclosing_instance() {
    let source = "class C { void f() { class Local<T> { class Member {} } Object bad = new Local<C>.Member[1]; Object any = new Local<?>.Member[1]; Object raw = new Local.Member[1]; } }";
    let (db, file) = exception_db(source);
    let found = run(&db, file, GenericArrayCreationCheck);
    assert_kinds(&found, &[K::GenericArrayCreation], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &found[0]).trim(),
        "new Local<C>.Member[1]"
    );
}

#[test]
fn generic_arity_revalidates_when_a_binary_declaration_parameter_count_changes() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let source = "class C { p.Box<C,C> value; }";
    let (mut db, file) = exception_db(source);
    for (signature, expected) in [
        (
            Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
            &[K::WrongNumberOfTypeArguments][..],
        ),
        (
            Some("<T:Ljava/lang/Object;U:Ljava/lang/Object;>Ljava/lang/Object;"),
            &[][..],
        ),
        (None, &[K::TypeDoesNotTakeParameters][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Box",
            signature,
            ..Default::default()
        });
        install_class_archive(&mut db, "arity-edit", &[("p/Box.class", &bytes)]);
        assert_kinds(&run(&db, file, GenericsArityCheck), expected, source);
    }
}
