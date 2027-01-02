// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type parameters in scope in a body, and what a name in a signature of a
//! local or an anonymous class names (JLS 6.3, 6.4.1, 8.1.4).

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_hir_queries::inner_class_type_id;
use vlie_hir_queries::inner_member_item;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::utils::in_scope_type_param_names;
use vlie_inference_context::utils::resolve_inner_signature_type;
use vlie_item_tree::MemberItem;
use vlie_item_tree::Name;
use vlie_item_tree::TypeRef;
use vlie_salsa::Db;
use vlie_salsa::SourceFile;
use vlie_salsa::TypeId;
use vlie_type_hierarchy::declared_bounds::function_type_params;
use vlie_type_model::Type;
use vlie_type_model::TypeKind;

use super::anonymous_method;
use super::class;
use super::local_method;
use super::member;
use super::nested_member;
use crate::support::context_of;
use crate::support::java;
use crate::support::kotlin;

/// The type parameter names in scope in `function`, in alphabetical order.
fn in_scope<'db>(db: &'db dyn Db, file: SourceFile, function: FunctionLoc<'db>) -> String {
    let ctx = context_of(db, file, function);
    let mut names: Vec<_> = in_scope_type_param_names(&ctx).into_iter().collect();
    names.sort();
    names.join(" ")
}

#[test]
fn a_java_body_sees_the_parameters_of_every_declaration_around_it() {
    let (db, file) = java(
        "class Outer<A> {
            <M, N> void generic() {}
            <K> Outer() {}
            Object field = null;
            class Middle<B> { class Inner<C> { <D> void deep() {} } }
            <P> void declaring() {
                new Object() { <X> void anonymous() {} };
                class Local<L> {
                    <Y> void local() { new Object() { void nested() {} }; }
                }
                class Plain { <Z> Plain() {} }
            }
        }",
    );
    let db = db.db();
    let declaring = member(db, file, 0, 4);
    let local = local_method(db, declaring, 0);
    for (function, expected) in [
        (member(db, file, 0, 0), "A M N"),
        (member(db, file, 0, 1), "A K"),
        (member(db, file, 0, 2), "A"),
        (nested_member(db, file, &[0, 3, 0], 0), "A B C D"),
        (declaring, "A P"),
        (anonymous_method(db, declaring, 0), "A P X"),
        (local, "A L P Y"),
        (anonymous_method(db, local, 0), "A L P Y"),
        (super::second_local_method(db, declaring, 0), "A P Z"),
    ] {
        assert_eq!(in_scope(db, file, function), expected);
    }
}

#[test]
fn a_kotlin_body_sees_the_parameters_of_its_function_or_property() {
    let (db, file) = kotlin(
        "fun <F> top() { object { fun <G> member() {} } }
         val <P> List<P>.size: Int get() = 1
         class Holder<H> {
             val <Q> Q.held: Int get() = 1
             fun <R> R.extension() {}
         }
         fun plain() {}",
    );
    let db = db.db();
    let id = file.file_id(db);
    let top = member(db, file, 0, 0);
    let getter =
        |item, property| FunctionLoc::accessor(db, id, ItemLoc::top_level(item), property, false);
    for (function, expected) in [
        (top, "F"),
        (anonymous_method(db, top, 0), "F G"),
        (getter(1, 0), "P"),
        (getter(2, 0), "H Q"),
        (member(db, file, 2, 1), "H R"),
        (FunctionLoc::class_init(db, id, ItemLoc::top_level(2)), "H"),
        (member(db, file, 3, 0), ""),
    ] {
        assert_eq!(in_scope(db, file, function), expected);
    }
}

#[test]
fn a_generic_method_of_an_object_in_a_script_body_sees_its_own_parameters() {
    let (db, file) = super::script(
        "fun <S> declared() {}
         consume(object { fun <G> member() {} })",
    );
    let db = db.db();
    let script = FunctionLoc::script(db, file.file_id(db));
    assert_eq!(in_scope(db, file, script), "");
    assert_eq!(in_scope(db, file, anonymous_method(db, script, 0)), "G");
}

/// What the written return type of the method that `ctx` types names, without
/// the method's own type parameters.
fn returned<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let Some(MemberItem::Method(method)) = inner_member_item(ctx.db, ctx.func) else {
        panic!("the body must be a method of a class in a body");
    };
    let written = method.return_type.as_ref().expect("a written return type");
    resolve_inner_signature_type(ctx, None, written)
}

/// The type variable that `ty` is.
fn variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> (TypeId<'db>, u16) {
    match ty.kind(db) {
        TypeKind::TypeParam { owner, index } => (*owner, *index),
        _ => panic!("{ty:?} must be a type variable"),
    }
}

/// The class that `ty` is a type of.
fn base<'db>(db: &'db dyn Db, ty: Type<'db>) -> TypeId<'db> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => *base,
        _ => panic!("{ty:?} must be a class type"),
    }
}

#[test]
fn a_signature_names_the_variables_of_every_declaration_around_it() {
    let (db, file) = java(
        "class Outer<A, B> {
            <P, Q> void method() {
                class Local<L, M> {
                    M own() { return null; }
                    Q declaring() { return null; }
                    B enclosing() { return null; }
                }
            }
            <C> Outer() { new Object() { C constructor() { return null; } }; }
        }",
    );
    let db = db.db();
    let method = member(db, file, 0, 0);
    let constructor = member(db, file, 0, 1);
    let local = inner_class_type_id(db, local_method(db, method, 0)).expect("a local class");
    let owner = |function| function_type_params(db, function).expect("a generic one").1;
    for (function, expected) in [
        (local_method(db, method, 0), (local, 1)),
        (local_method(db, method, 1), (owner(method), 1)),
        (
            local_method(db, method, 2),
            (class(db, file, &["Outer"]), 1),
        ),
        (
            anonymous_method(db, constructor, 0),
            (owner(constructor), 0),
        ),
    ] {
        let ctx = context_of(db, file, function);
        assert_eq!(variable(db, returned(&ctx)), expected);
    }
}

#[test]
fn the_own_variables_of_a_method_come_first() {
    let (db, file) = java(
        "class Outer<T> {
            void method() { new Object() { T own() { return null; } }; }
        }",
    );
    let db = db.db();
    let function = anonymous_method(db, member(db, file, 0, 0), 0);
    let ctx = context_of(db, file, function);
    let outer = class(db, file, &["Outer"]);
    assert_eq!(variable(db, returned(&ctx)), (outer, 0));

    let owner = TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["own"]),
    );
    let written = TypeRef::named([], Name::new("T"));
    let own = [("S", 0), ("T", 1)];
    let given = resolve_inner_signature_type(&ctx, Some((&own, owner)), &written);
    assert_eq!(variable(db, given), (owner, 1));
}

#[test]
fn a_signature_names_the_member_types_of_the_classes_around_it() {
    let (db, file) = java(
        "class Base { static class Inherited {} static class Hidden {} }
         class Outer {
             static class Member {}
             static class Hidden {}
             void method() {
                 new Base() {
                     Member member() { return null; }
                     Inherited inherited() { return null; }
                     Hidden nearest() { return null; }
                     Outer.Hidden qualified() { return null; }
                     Base top() { return null; }
                 };
             }
         }",
    );
    let db = db.db();
    let method = member(db, file, 1, 2);
    for (index, expected) in [
        ["Outer", "Member"].as_slice(),
        &["Base", "Inherited"],
        &["Base", "Hidden"],
        &["Outer", "Hidden"],
        &["Base"],
    ]
    .into_iter()
    .enumerate()
    {
        let index = u32::try_from(index).expect("few methods");
        let ctx = context_of(db, file, anonymous_method(db, method, index));
        assert_eq!(
            base(db, returned(&ctx)),
            class(db, file, expected),
            "{expected:?}"
        );
    }
}

/// A class that a body declares, and a member type that a class inside it
/// inherits, shadow a type variable of the class around the body (JLS 6.4.1).
#[test]
fn an_inner_type_shadows_the_variable_of_the_declared_class() {
    let (db, file) = java(
        "class Base { static class T {} }
         class Outer<T> {
             void local() {
                 class T {}
                 new Object() { T shadowed() { return null; } };
             }
             void inherited() { new Base() { T shadowed() { return null; } }; }
         }",
    );
    let db = db.db();
    let ctx = context_of(db, file, anonymous_method(db, member(db, file, 1, 0), 0));
    let given = base(db, returned(&ctx));
    assert!(vlie_hir_queries::is_local_or_anonymous(db, given));
    let ctx = context_of(db, file, anonymous_method(db, member(db, file, 1, 1), 0));
    assert_eq!(base(db, returned(&ctx)), class(db, file, &["Base", "T"]));
}

#[test]
fn a_member_of_a_kotlin_object_names_what_is_around_it() {
    let (db, file) = kotlin(
        "class Holder<H> {
             class Nested
             fun <F> method() {
                 object {
                     fun holder(): H? = null
                     fun function(): F? = null
                     fun nested(): Nested? = null
                 }
             }
         }
         val <P> List<P>.made: Any get() = object { fun property(): P? = null }",
    );
    let db = db.db();
    let method = member(db, file, 0, 1);
    let getter = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(1), 0, false);
    let owner = |function| function_type_params(db, function).expect("a generic one").1;
    for (function, expected) in [
        (
            anonymous_method(db, method, 0),
            class(db, file, &["Holder"]),
        ),
        (anonymous_method(db, method, 1), owner(method)),
        (anonymous_method(db, getter, 0), owner(getter)),
    ] {
        let ctx = context_of(db, file, function);
        assert_eq!(variable(db, returned(&ctx)), (expected, 0));
    }
    let ctx = context_of(db, file, anonymous_method(db, method, 2));
    let nested = class(db, file, &["Holder", "Nested"]);
    assert_eq!(base(db, returned(&ctx)), nested);
}

#[test]
fn a_name_that_nothing_declares_names_an_unresolved_type() {
    let (db, file) = java("class Outer { void m() { new Object() { Gone gone() {} }; } }");
    let db = db.db();
    let ctx = context_of(db, file, anonymous_method(db, member(db, file, 0, 0), 0));
    assert!(returned(&ctx).has_error(db));
}
