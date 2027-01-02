// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_mapping::operator_extension_lookup`.

use vlie_declaration_index::source_facade;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_inference_candidate_mapping::operator_extension_lookup::{
    is_operator, operator_extension,
};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_item_tree::PackageName;
use vlie_name_resolution::{ResolvedName, import_map::file_import_map};
use vlie_salsa::{Language, TestDb};
use vlie_type_model::{Nullability, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    member_indices_named, resolve_class,
};

#[test]
fn is_operator_recognizes_direct_kotlin_operator_and_rejects_plain_member() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Vec {\n\
             operator fun plus(other: Vec): Vec = this\n\
             fun minus(other: Vec): Vec = this\n\
         }\n\
         fun caller(v: Vec) {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let vec_tid = resolve_class(d, "p", "Vec");
    let plus_idx = member_index_named(d, vec_tid, "plus");
    let minus_idx = member_index_named(d, vec_tid, "minus");
    let ctx = context_for(d, sf, 1, 0);

    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: vec_tid,
            member_index: plus_idx,
        }
    ));
    assert!(is_operator(
        &ctx,
        &ResolvedName::Extension {
            receiver: vec_tid,
            member_index: plus_idx,
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: vec_tid,
            member_index: minus_idx,
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: vec_tid,
            member_index: 999,
        }
    ));
}

#[test]
fn is_operator_accepts_java_methods_without_operator_modifier() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JNum {\n\
             public JNum plus(JNum other) { return this; }\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let jnum = resolve_class(d, "p", "JNum");
    let plus_idx = member_index_named(d, jnum, "plus");
    let ctx = context_for(d, sf, 0, 0);

    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: jnum,
            member_index: plus_idx,
        }
    ));
}

#[test]
fn is_operator_handles_locals_captures_non_callables_and_top_level_functions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package p\n\
         operator fun String.times(n: Int): String = this\n\
         fun String.notOp(n: Int): String = this\n\
         fun caller(x: Int) {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 2, 0);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("parameter binding");

    assert!(is_operator(&ctx, &ResolvedName::Local(binding)));
    assert!(is_operator(
        &ctx,
        &ResolvedName::Captured {
            owner: ctx.func,
            binding,
        }
    ));
    assert!(is_operator(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        }
    ));
    assert!(!is_operator(&ctx, &ResolvedName::Type(string_tid)));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Package(PackageName(Box::new([])))
    ));
    assert!(!is_operator(&ctx, &ResolvedName::Error));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::ScriptProperty {
            file: file_id,
            item_index: 0,
        }
    ));
}

#[test]
fn is_operator_handles_script_top_level_functions_via_source_function_fallback() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (kts, kts_id) = db.add_file_lang(
        "operator fun Int.plus(other: String): Int = this\n\
         fun Int.minus(other: String): Int = this\n",
        Language::KotlinScript,
    );
    db.seal_workspace();
    let d = db.db();
    let func = FunctionLoc::script(d, kts_id);
    let bwsm = function_body(d, func);
    let fim = file_import_map(d, kts);
    let ctx = InferenceContext::new(d, func, bwsm, fim);

    assert!(is_operator(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: kts_id,
            item_index: 0,
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: kts_id,
            item_index: 1,
        }
    ));
}

#[test]
fn is_operator_inherits_modifier_through_overrides_transitively_and_from_java() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JavaBase {\n\
             public JavaBase plus(int x) { return this; }\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface Root {\n\
             operator fun plus(x: Int): Int\n\
             fun minus(x: Int): Int\n\
         }\n\
         open class Mid : Root {\n\
             override fun plus(x: Int): Int = x\n\
             override fun minus(x: Int): Int = x\n\
         }\n\
         class Leaf : Mid() {\n\
             override fun plus(x: Int): Int = x\n\
             override fun minus(x: Int): Int = x\n\
         }\n\
         class KotlinOverJava : JavaBase() {\n\
             override fun plus(x: Int): JavaBase = this\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let leaf = resolve_class(d, "p", "Leaf");
    let over_java = resolve_class(d, "p", "KotlinOverJava");
    let ctx = context_for(d, sf, 4, 0);

    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: leaf,
            member_index: member_index_named(d, leaf, "plus"),
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: leaf,
            member_index: member_index_named(d, leaf, "minus"),
        }
    ));
    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: over_java,
            member_index: member_index_named(d, over_java, "plus"),
        }
    ));
}

#[test]
fn is_operator_checks_arity_and_parameter_erasure_on_override_candidates() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             open operator fun plus(x: Int): Int = x\n\
             open fun plus(x: String): Int = 0\n\
             open fun plus(x: Int, y: Int): Int = x\n\
         }\n\
         class Sub : Base() {\n\
             override fun plus(x: Int): Int = x\n\
             override fun plus(x: String): Int = 1\n\
             override fun plus(x: Int, y: Int): Int = y\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let sub = resolve_class(d, "p", "Sub");
    let plus_indices = member_indices_named(d, sub, "plus");
    assert_eq!(plus_indices.len(), 3);
    let ctx = context_for(d, sf, 2, 0);

    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: sub,
            member_index: plus_indices[0],
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: sub,
            member_index: plus_indices[1],
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: sub,
            member_index: plus_indices[2],
        }
    ));
}

#[test]
fn is_operator_handles_diamond_generic_unresolved_and_cyclic_hierarchies() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface Top {\n\
             operator fun get(i: Int): String\n\
         }\n\
         interface Left : Top\n\
         interface Right : Top\n\
         class Diamond : Left, Right {\n\
             override fun get(i: Int): String = \"\"\n\
         }\n\
         open class GenericBase<T> {\n\
             open operator fun plus(x: T): T = x\n\
         }\n\
         class GenericSub : GenericBase<String>() {\n\
             override fun plus(x: String): String = x\n\
         }\n\
         class UnresolvedSub : MissingSuper() {\n\
             override fun plus(x: Int): Int = x\n\
         }\n\
         open class CycleA : CycleB() {\n\
             override fun plus(x: Int): Int = x\n\
         }\n\
         open class CycleB : CycleA()\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let diamond = resolve_class(d, "p", "Diamond");
    let gen_sub = resolve_class(d, "p", "GenericSub");
    let unresolved = resolve_class(d, "p", "UnresolvedSub");
    let cycle_a = resolve_class(d, "p", "CycleA");
    let ctx = context_for(d, sf, 9, 0);

    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: diamond,
            member_index: member_index_named(d, diamond, "get"),
        }
    ));
    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: gen_sub,
            member_index: member_index_named(d, gen_sub, "plus"),
        }
    ));
    assert!(is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: unresolved,
            member_index: member_index_named(d, unresolved, "plus"),
        }
    ));
    assert!(!is_operator(
        &ctx,
        &ResolvedName::Member {
            owner: cycle_a,
            member_index: member_index_named(d, cycle_a, "plus"),
        }
    ));
}

#[test]
fn operator_extension_builds_candidate_for_non_dispatched_top_level_and_member_extensions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Box\n\
         operator fun Box.plus(other: Box): Box = this\n\
         fun Box.minus(other: Box): Box = this\n\
         class Scope {\n\
             operator fun Box.times(n: Int): Box = this\n\
             fun Box.div(n: Int): Box = this\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf).expect("facade");
    let box_tid = resolve_class(d, "p", "Box");
    let scope_tid = resolve_class(d, "p", "Scope");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let ctx = context_for(d, sf, 4, 0);
    let box_ty = applied_ty(d, box_tid, &[], Nullability::NotNull);
    let int_ty = applied_ty(d, int_tid, &[], Nullability::NotNull);

    let plus_reached = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "plus"),
    });
    assert!(!plus_reached.is_dispatched());
    let plus_cand = operator_extension(&ctx, &plus_reached).expect("operator extension candidate");
    assert_eq!(plus_cand.params, vec![box_ty, box_ty]);

    let minus_reached = Reached::declared(ResolvedName::Member {
        owner: facade,
        member_index: member_index_named(d, facade, "minus"),
    });
    assert!(operator_extension(&ctx, &minus_reached).is_none());

    let times_reached = Reached::declared(ResolvedName::Member {
        owner: scope_tid,
        member_index: member_index_named(d, scope_tid, "times"),
    });
    let times_cand = operator_extension(&ctx, &times_reached).expect("member operator extension");
    assert_eq!(times_cand.params, vec![box_ty, int_ty]);

    let div_reached = Reached::declared(ResolvedName::Member {
        owner: scope_tid,
        member_index: member_index_named(d, scope_tid, "div"),
    });
    assert!(operator_extension(&ctx, &div_reached).is_none());
}

#[test]
fn operator_extension_handles_dispatched_generic_member_extensions_and_overrides() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class GenericHost<T> {\n\
             open operator fun T.plus(other: T): T = this\n\
             fun T.minus(other: T): T = this\n\
             operator fun plainOp(x: T): T = x\n\
         }\n\
         class SubHost<T> : GenericHost<T>() {\n\
             override fun T.plus(other: T): T = other\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "GenericHost");
    let sub_host = resolve_class(d, "p", "SubHost");
    let string_tid = resolve_class(d, "kotlin", "String");
    let ctx = context_for(d, sf, 2, 0);
    let str_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let host_str = applied_ty(d, host, &[TypeArg::Invariant(str_ty)], Nullability::NotNull);
    let sub_str = applied_ty(
        d,
        sub_host,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let plus_reached = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: host,
            member_index: member_index_named(d, host, "plus"),
        },
        host_str,
    );
    assert!(plus_reached.is_dispatched());
    let plus_cand = operator_extension(&ctx, &plus_reached).expect("dispatched operator extension");
    assert_eq!(plus_cand.params, vec![str_ty, str_ty]);
    assert_eq!(plus_cand.dispatch, Some(host_str));

    let sub_plus = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: sub_host,
            member_index: member_index_named(d, sub_host, "plus"),
        },
        sub_str,
    );
    assert!(sub_plus.is_dispatched());
    let sub_cand =
        operator_extension(&ctx, &sub_plus).expect("overridden dispatched operator extension");
    assert_eq!(sub_cand.params, vec![str_ty, str_ty]);
    assert_eq!(sub_cand.dispatch, Some(sub_str));

    let minus_reached = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: host,
            member_index: member_index_named(d, host, "minus"),
        },
        host_str,
    );
    assert!(minus_reached.is_dispatched());
    assert!(operator_extension(&ctx, &minus_reached).is_none());

    let plain_op = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: host,
            member_index: member_index_named(d, host, "plainOp"),
        },
        host_str,
    );
    assert!(plain_op.is_dispatched());
    assert!(operator_extension(&ctx, &plain_op).is_none());
}
