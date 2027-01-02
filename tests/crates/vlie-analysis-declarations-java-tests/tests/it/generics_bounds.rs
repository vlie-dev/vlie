// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checked::exception_db;
use crate::support::{assert_kinds, cases, diagnostic_text, run};
use vlie_analysis_declarations_java::generics::*;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

#[test]
fn type_form_reports_primitive_wildcard_bounds_at_wildcard_and_allows_qualified_names() {
    let source = "\
        class Outer { static class T<X> {} } \
        class Box<T> { \
            Box<? extends int> upper; \
            Box<? super boolean> lower; \
            Outer.T<Box<int[]>> qualifiedMember; \
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, TypeFormCheck);
    assert_kinds(
        &found,
        &[K::PrimitiveTypeArgument, K::PrimitiveTypeArgument],
        source,
    );
    assert_eq!(found[0].args[0], "int");
    assert_eq!(diagnostic_text(source, &found[0]), "? extends int");
    assert_eq!(found[1].args[0], "boolean");
    assert_eq!(diagnostic_text(source, &found[1]), "? super boolean");
}

#[test]
fn malformed_bounds_and_generic_arrays_cover_callable_type_params_and_diamonds() {
    cases(
        MalformedBoundsCheck,
        &[
            (
                "interface I {} interface J {} class A { <T, U extends T & I & J> void f() {} <X, Y extends X & I> A() {} }",
                &[
                    K::MalformedTypeParameterBounds,
                    K::MalformedTypeParameterBounds,
                ],
            ),
            (
                "class Outer { interface T {} } interface I {} class A<T, U extends Outer.T & I> {}",
                &[],
            ),
        ],
    );

    let arr_src = "\
        class Box<T> { class Inner<U> {} } \
        class Use { \
            Object a = new Box<>[1]; \
            Object b = new Box<? super Use>[1]; \
            Object c = new Box<?>[1][2]; \
            Object d = new Box<Use>.Inner[1]; \
        }";
    let (db, file) = exception_db(arr_src);
    let found = run(&db, file, GenericArrayCreationCheck);
    assert_kinds(
        &found,
        &[K::GenericArrayCreation, K::GenericArrayCreation],
        arr_src,
    );
    assert_eq!(
        found
            .iter()
            .map(|d| diagnostic_text(arr_src, d).trim())
            .collect::<Vec<_>>(),
        ["new Box<>[1]", "new Box<? super Use>[1]"]
    );
}

#[test]
fn generic_throwable_detects_local_and_error_hierarchies_and_revalidates() {
    let source = "\
        class Direct<T> extends Throwable {} \
        class ViaError<T> extends Error {} \
        class MissingSuper<T> extends Missing {} \
        class ViaParent<T> extends Parent {} \
        class Host { \
            void f(int selector) { \
                class LocalBase extends Exception {} \
                class LocalGeneric<T> extends LocalBase {} \
                switch (selector) { \
                    case 0: \
                        class SwitchBase extends Exception {} \
                        class SwitchGeneric<T> extends SwitchBase {} \
                        break; \
                    default: \
                        break; \
                } \
            } \
        }";
    let (mut db, file) = exception_db(source);
    let (parent, _) = db.add_java("class Parent extends Exception {}");
    db.seal_workspace();

    let found = run(&db, file, GenericThrowableCheck);
    assert_kinds(&found, &[K::GenericThrowable; 5], source);
    assert_eq!(
        found
            .iter()
            .map(|d| diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        ["Throwable", "Error", "Parent", "LocalBase", "SwitchBase"]
    );

    db.set_file_text(parent, "class Parent {}");
    assert_kinds(
        &run(&db, file, GenericThrowableCheck),
        &[K::GenericThrowable; 4],
        source,
    );
    db.set_file_text(parent, "class Parent extends Exception {}");
    assert_eq!(run(&db, file, GenericThrowableCheck), found);
}

#[test]
fn select_from_type_variable_covers_interface_headers_type_bounds_and_call_receivers() {
    cases(
        SelectFromTypeVarCheck,
        &[
            (
                "class B { static class Member {} } interface Super<E> {} interface Sub<T extends B> extends Super<T.Member> {}",
                &[K::CannotSelectFromTypeVariable],
            ),
            (
                "class B { static class Member {} } interface Super<E> {} class Sub<T extends B> implements Super<T.Member> {}",
                &[K::CannotSelectFromTypeVariable],
            ),
            (
                "class B { static class Member {} } class Sub<T extends B, U extends T.Member> { static Sub<?, ?> make() { return null; } Object f() { return make().toString(); } }",
                &[],
            ),
        ],
    );
}

#[test]
fn nested_selection_walks_intermediate_plain_classes_between_generic_owners() {
    let source = "\
        class O<T> { \
            class Mid { \
                class Leaf<U> {} \
                static class StaticLeaf {} \
            } \
        } \
        class Use { \
            O.Mid.Leaf<Use> rawOuter; \
            O<Use>.Mid.Leaf rawLeaf; \
            O<Use>.Mid.StaticLeaf staticOnParam; \
            O<Use>.Mid.Leaf<Use> wellFormed; \
            O.Mid.Leaf rawAll; \
        }";
    let (mut db, file) = TestDb::single_java(source);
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
            .map(|d| diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        [
            "O.Mid.Leaf<Use>",
            "O<Use>.Mid.Leaf",
            "O<Use>.Mid.StaticLeaf"
        ]
    );
}
