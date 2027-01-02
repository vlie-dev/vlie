// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for raw-type erasure, member accessibility, and maximally specific
//! Java candidate tie-breaking in `invocation_checks`.

use vlie_inference_invocation_checks::invocation_checks::{
    is_erased_by_raw_type, member_accessible, tie,
};
use vlie_inference_receiver_lookup::overload_inputs::Tie;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, make_candidate,
    member_index_named, resolve_class,
};

// ── is_erased_by_raw_type ──────────────────────────────────────────────────

#[test]
fn is_erased_by_raw_type_distinguishes_raw_parameterized_static_implicit_self_and_kotlin() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             void inst(T x) {}\n\
             static <U> void stat(U x) {}\n\
         }\n\
         class RawSub extends Box {\n\
             void callImplicit() {}\n\
         }\n\
         class ParamSub extends Box<String> {\n\
             void callImplicit() {}\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();

    let ctx_raw_sub = context_for(db.db(), sf, 1, 0);
    let ctx_param_sub = context_for(db.db(), sf, 2, 0);

    let box_id = resolve_class(ctx_raw_sub.db, "", "Box");
    let string_ty = applied_ty(
        ctx_raw_sub.db,
        resolve_class(ctx_raw_sub.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let raw_box = applied_ty(ctx_raw_sub.db, box_id, &[], Nullability::Unknown);
    let param_box = applied_ty(
        ctx_raw_sub.db,
        box_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::Unknown,
    );

    let inst = ResolvedName::Member {
        owner: box_id,
        member_index: member_index_named(ctx_raw_sub.db, box_id, "inst"),
    };
    let stat = ResolvedName::Member {
        owner: box_id,
        member_index: member_index_named(ctx_raw_sub.db, box_id, "stat"),
    };
    let local = ResolvedName::Local(vlie_hir_queries::BindingId::from_raw(
        la_arena::RawIdx::from_u32(0),
    ));

    // Non-member, static member, and missing explicit receiver are never raw-erased.
    assert!(!is_erased_by_raw_type(
        &ctx_raw_sub,
        &local,
        false,
        Some(raw_box)
    ));
    assert!(!is_erased_by_raw_type(
        &ctx_raw_sub,
        &stat,
        false,
        Some(raw_box)
    ));
    assert!(!is_erased_by_raw_type(&ctx_raw_sub, &inst, false, None));

    // Explicit raw receiver erases instance member; explicit parameterized receiver does not.
    assert!(is_erased_by_raw_type(
        &ctx_raw_sub,
        &inst,
        false,
        Some(raw_box)
    ));
    assert!(!is_erased_by_raw_type(
        &ctx_raw_sub,
        &inst,
        false,
        Some(param_box)
    ));

    // Implicit `this` inside `RawSub extends Box` erases inherited member; `ParamSub extends Box<String>` does not.
    assert!(is_erased_by_raw_type(&ctx_raw_sub, &inst, true, None));
    assert!(!is_erased_by_raw_type(&ctx_param_sub, &inst, true, None));

    // Kotlin caller never applies Java raw-type erasure.
    let (mut kt_db, kt_sf) = TestDb::single_kotlin("fun f() {}");
    kt_db.add_java("class Box<T> { void inst(T x) {} }");
    add_java_lang_stubs(&mut kt_db);
    add_kotlin_stdlib_stubs(&mut kt_db);
    kt_db.seal_workspace();
    let kt_ctx = context_for(kt_db.db(), kt_sf, 0, 0);
    let kt_box = resolve_class(kt_ctx.db, "", "Box");
    let kt_inst = ResolvedName::Member {
        owner: kt_box,
        member_index: member_index_named(kt_ctx.db, kt_box, "inst"),
    };
    let kt_raw_box = applied_ty(kt_ctx.db, kt_box, &[], Nullability::Unknown);
    assert!(!is_erased_by_raw_type(
        &kt_ctx,
        &kt_inst,
        false,
        Some(kt_raw_box)
    ));
}

// ── member_accessible ──────────────────────────────────────────────────────

#[test]
fn member_accessible_enforces_public_protected_package_and_private_visibility() {
    let (mut db, caller_sf) = TestDb::single_java(
        "package caller;\n\
         class Unrelated {\n\
             void m() {}\n\
         }\n\
         class Sub extends other.Host {\n\
             void m() {}\n\
         }",
    );
    let (same_pkg_sf, _) = db.add_java(
        "package other;\n\
         public class Host {\n\
             public void pubM() {}\n\
             protected void protM() {}\n\
             void pkgM() {}\n\
             private void privM() {}\n\
         }\n\
         class Peer {\n\
             void m() {}\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();

    let unrelated_ctx = context_for(db.db(), caller_sf, 0, 0);
    let sub_ctx = context_for(db.db(), caller_sf, 1, 0);
    let peer_ctx = context_for(db.db(), same_pkg_sf, 1, 0);

    let host_id = resolve_class(unrelated_ctx.db, "other", "Host");
    let pub_m = ResolvedName::Member {
        owner: host_id,
        member_index: member_index_named(unrelated_ctx.db, host_id, "pubM"),
    };
    let prot_m = ResolvedName::Member {
        owner: host_id,
        member_index: member_index_named(unrelated_ctx.db, host_id, "protM"),
    };
    let pkg_m = ResolvedName::Member {
        owner: host_id,
        member_index: member_index_named(unrelated_ctx.db, host_id, "pkgM"),
    };
    let priv_m = ResolvedName::Member {
        owner: host_id,
        member_index: member_index_named(unrelated_ctx.db, host_id, "privM"),
    };
    let non_member = ResolvedName::Local(vlie_hir_queries::BindingId::from_raw(
        la_arena::RawIdx::from_u32(0),
    ));

    assert!(member_accessible(&unrelated_ctx, &non_member));

    // Unrelated class in another package: only public is accessible.
    assert!(member_accessible(&unrelated_ctx, &pub_m));
    assert!(!member_accessible(&unrelated_ctx, &prot_m));
    assert!(!member_accessible(&unrelated_ctx, &pkg_m));
    assert!(!member_accessible(&unrelated_ctx, &priv_m));

    // Subclass in another package: public and protected are accessible; package and private are not.
    assert!(member_accessible(&sub_ctx, &pub_m));
    assert!(member_accessible(&sub_ctx, &prot_m));
    assert!(!member_accessible(&sub_ctx, &pkg_m));
    assert!(!member_accessible(&sub_ctx, &priv_m));

    // Same-package peer: public, protected, and package-private are accessible; private is not.
    assert!(member_accessible(&peer_ctx, &pub_m));
    assert!(member_accessible(&peer_ctx, &prot_m));
    assert!(member_accessible(&peer_ctx, &pkg_m));
    assert!(!member_accessible(&peer_ctx, &priv_m));
}

// ── tie (plus private override_equivalent & overrides behavior) ────────────

#[test]
fn tie_picks_identical_overriding_and_concrete_over_abstract_candidates() {
    let (mut db, sf) = TestDb::single_java(
        "interface TopI {\n\
             void f(int x);\n\
             String toString();\n\
         }\n\
         interface SubI extends TopI {\n\
             void f(int x);\n\
         }\n\
         interface SiblingI {\n\
             void f(int x);\n\
             void f(String s);\n\
         }\n\
         class Base {\n\
             public void f(int x) {}\n\
             private void secret(int x) {}\n\
         }\n\
         class Derived extends Base {\n\
             public void f(int x) {}\n\
             public void secret(int x) {}\n\
         }\n\
         class Use { void m() {} }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 5, 0);

    let top_i = resolve_class(ctx.db, "", "TopI");
    let sub_i = resolve_class(ctx.db, "", "SubI");
    let sibling_i = resolve_class(ctx.db, "", "SiblingI");
    let base = resolve_class(ctx.db, "", "Base");
    let derived = resolve_class(ctx.db, "", "Derived");
    let object_id = resolve_class(ctx.db, "java.lang", "Object");

    let int_ty = Type::new(
        ctx.db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    let unit_ty = Type::new(ctx.db, TypeKind::Unit, Nullability::NotNull);
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );

    let mut top_f = make_candidate(
        ResolvedName::Member {
            owner: top_i,
            member_index: member_index_named(ctx.db, top_i, "f"),
        },
        "f",
        vec![int_ty],
        unit_ty,
    );
    top_f.is_abstract = true;

    let mut sub_f = make_candidate(
        ResolvedName::Member {
            owner: sub_i,
            member_index: member_index_named(ctx.db, sub_i, "f"),
        },
        "f",
        vec![int_ty],
        unit_ty,
    );
    sub_f.is_abstract = true;

    let mut sib_f_int = make_candidate(
        ResolvedName::Member {
            owner: sibling_i,
            member_index: 0,
        },
        "f",
        vec![int_ty],
        unit_ty,
    );
    sib_f_int.is_abstract = true;

    let mut sib_f_str = make_candidate(
        ResolvedName::Member {
            owner: sibling_i,
            member_index: 1,
        },
        "f",
        vec![string_ty],
        unit_ty,
    );
    sib_f_str.is_abstract = true;

    let base_f = make_candidate(
        ResolvedName::Member {
            owner: base,
            member_index: member_index_named(ctx.db, base, "f"),
        },
        "f",
        vec![int_ty],
        unit_ty,
    );
    let derived_f = make_candidate(
        ResolvedName::Member {
            owner: derived,
            member_index: member_index_named(ctx.db, derived, "f"),
        },
        "f",
        vec![int_ty],
        unit_ty,
    );

    // 1. Identical candidate returns Tie::First.
    assert_eq!(tie(&ctx, &base_f, &base_f), Tie::First);

    // 2. Non-override-equivalent signatures return Tie::Neither.
    assert_eq!(tie(&ctx, &sib_f_int, &sib_f_str), Tie::Neither);

    // 3. Subclass overriding superclass wins in either argument order.
    assert_eq!(tie(&ctx, &derived_f, &base_f), Tie::First);
    assert_eq!(tie(&ctx, &base_f, &derived_f), Tie::Second);

    // 4. Subinterface overriding superinterface wins in either argument order.
    assert_eq!(tie(&ctx, &sub_f, &top_f), Tie::First);
    assert_eq!(tie(&ctx, &top_f, &sub_f), Tie::Second);

    // 5. Unrelated override-equivalent abstract methods tie (Tie::Neither).
    assert_eq!(tie(&ctx, &top_f, &sib_f_int), Tie::Neither);

    // 6. Concrete class method beats unrelated abstract interface method (including Object.toString vs interface toString).
    assert_eq!(tie(&ctx, &base_f, &sib_f_int), Tie::First);
    assert_eq!(tie(&ctx, &sib_f_int, &base_f), Tie::Second);

    let obj_to_string = make_candidate(
        ResolvedName::Member {
            owner: object_id,
            member_index: member_index_named(ctx.db, object_id, "toString"),
        },
        "toString",
        vec![],
        string_ty,
    );
    let mut iface_to_string = make_candidate(
        ResolvedName::Member {
            owner: top_i,
            member_index: member_index_named(ctx.db, top_i, "toString"),
        },
        "toString",
        vec![],
        string_ty,
    );
    iface_to_string.is_abstract = true;
    assert_eq!(tie(&ctx, &iface_to_string, &obj_to_string), Tie::Second);
    assert_eq!(tie(&ctx, &obj_to_string, &iface_to_string), Tie::First);

    // 7. Two concrete unrelated override-equivalent methods tie (derived.secret does NOT override private base.secret).
    let base_secret = make_candidate(
        ResolvedName::Member {
            owner: base,
            member_index: member_index_named(ctx.db, base, "secret"),
        },
        "secret",
        vec![int_ty],
        unit_ty,
    );
    let derived_secret = make_candidate(
        ResolvedName::Member {
            owner: derived,
            member_index: member_index_named(ctx.db, derived, "secret"),
        },
        "secret",
        vec![int_ty],
        unit_ty,
    );
    assert_eq!(tie(&ctx, &derived_secret, &base_secret), Tie::Neither);
}
