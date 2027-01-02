// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `resolve_narrow_target` on bare/qualified chains, Java interop,
//! and alias-aware `resolve_fact_target`.

use smol_str::SmolStr;
use vlie_hir_queries::{Expr, NarrowRoot, NarrowTarget, ParameterlessLambda, PropertyReceiver};
use vlie_inference_contract_attribution_kotlin::narrow_places::{
    resolve_fact_target, resolve_narrow_target,
};
use vlie_inference_flow_facts::place_read;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::Nullability;

use super::{
    StubWalk, add_kotlin_and_java_stubs, attach_implicit_it, attach_lambda_receiver, binding_named,
    class_method_context, class_ty, find_all_field_accesses, find_all_lambdas, find_all_paths,
    find_field_access, find_path, kotlin_fixture, kotlin_with_java_fixture, top_level_fn_context,
    top_level_property_accessor_context,
};
use crate::common::{find_expr, member_index_named, resolve_class};

#[test]
fn bare_member_inherited_top_level_and_import_aliased_properties() {
    let mut db = TestDb::new();
    add_kotlin_and_java_stubs(&mut db);
    db.add_kotlin(
        "package defs\n\
         val originalTop: Any? = null\n\
         open class Base { val inherited: Any? = null }\n",
    );
    let (use_sf, _) = db.add_kotlin(
        "package app\n\
         import defs.Base\n\
         import defs.originalTop as aliasedTop\n\
         class Sub : Base() {\n\
             val own: Any? = null\n\
             fun readAll() {\n\
                 val a = own\n\
                 val b = inherited\n\
                 val c = aliasedTop\n\
                 val d = this.own\n\
                 val e = this@Sub.inherited\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = class_method_context(db.db(), use_sf, "app", "Sub", "readAll");
    let sub_tid = resolve_class(db.db(), "app", "Sub");

    let own_path = find_path(&ctx, "own");
    let inherited_path = find_path(&ctx, "inherited");
    let aliased_path = find_path(&ctx, "aliasedTop");
    let this_own = find_field_access(&ctx, "own");
    let this_inherited = find_field_access(&ctx, "inherited");

    // Own member and inherited member both key on the enclosing dispatch class `Sub`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, own_path),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(sub_tid),
            name: SmolStr::new("own"),
        })
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, inherited_path),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(sub_tid),
            name: SmolStr::new("inherited"),
        })
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, this_own),
        resolve_narrow_target::<StubWalk>(&ctx, own_path)
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, this_inherited),
        resolve_narrow_target::<StubWalk>(&ctx, inherited_path)
    );

    // Import alias resolves to the declared property name `originalTop`, not `aliasedTop`.
    let aliased_target = resolve_narrow_target::<StubWalk>(&ctx, aliased_path);
    match aliased_target {
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(_),
            name,
        }) => assert_eq!(name.as_str(), "originalTop"),
        other => panic!("expected Dispatch property `originalTop`, got {other:?}"),
    }
}

#[test]
fn extension_property_uses_property_receivers_override_and_supplying_receiver_priority() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Item { val label: Any? = null }\n\
         fun withItem(block: Item.() -> Unit) {}\n\
         fun withNullable(block: Item?.() -> Unit) {}\n\
         fun Item.check() {\n\
             val direct = label\n\
             withNullable {\n\
                 val inNull = label\n\
                 withItem {\n\
                     val inNonNull = label\n\
                 }\n\
             }\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let item_tid = resolve_class(db.db(), "demo", "Item");
    let label_idx = member_index_named(db.db(), item_tid, "label");
    let item_non_null = class_ty(db.db(), "demo", "Item", Nullability::NotNull);
    let item_nullable = class_ty(db.db(), "demo", "Item", Nullability::Nullable);

    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 2);
    let null_scope = attach_lambda_receiver(&mut ctx, lambdas[0], item_nullable);
    let non_null_scope = attach_lambda_receiver(&mut ctx, lambdas[1], item_non_null);

    let labels = find_all_paths(&ctx, "label");
    assert_eq!(labels.len(), 3);
    for &expr in &labels {
        ctx.in_progress.path_resolutions.insert(
            expr,
            ResolvedName::Extension {
                receiver: item_tid,
                member_index: label_idx,
            },
        );
    }

    // `direct` resolves to the declared extension receiver.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, labels[0]),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: SmolStr::new("label"),
        })
    );

    // `inNull`: outer extension receiver is non-nullable, so supplying_receiver prefers it over
    // the nullable inner lambda receiver.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, labels[1]),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(ctx.func),
            name: SmolStr::new("label"),
        })
    );

    // `inNonNull`: innermost non-nullable lambda receiver wins.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, labels[2]),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Lambda {
                owner: ctx.func,
                scope: non_null_scope,
            },
            name: SmolStr::new("label"),
        })
    );

    // Explicit `ctx.property_receivers` overrides `supplying_receiver`.
    let forced = PropertyReceiver::Lambda {
        owner: ctx.func,
        scope: null_scope,
    };
    ctx.property_receivers.insert(labels[1], forced);
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, labels[1]),
        Some(NarrowTarget::Property {
            receiver: forced,
            name: SmolStr::new("label"),
        })
    );
}

#[test]
fn non_read_candidates_and_unsupported_expression_shapes_return_none() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box {\n\
             fun action(): Int = 1\n\
             val x: Any? = null\n\
         }\n\
         fun topFn(): Box = Box()\n\
         fun check(a: Any?) {\n\
             val p1 = topFn\n\
             val p2 = action\n\
             val p3 = missingName\n\
             val p4 = scriptProp\n\
             val c1 = a as? Box\n\
             val c2 = a as Box\n\
             val c3 = (a as? Box)?.x\n\
             val c4 = topFn().x\n\
             val c5 = 42\n\
             val c6 = a!!\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "check");
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let action_idx = member_index_named(db.db(), box_tid, "action");

    let p1 = find_path(&ctx, "topFn");
    let p2 = find_path(&ctx, "action");
    let p3 = find_path(&ctx, "missingName");
    let p4 = find_path(&ctx, "scriptProp");

    ctx.in_progress.path_resolutions.insert(
        p2,
        ResolvedName::Member {
            owner: box_tid,
            member_index: action_idx,
        },
    );
    ctx.in_progress
        .path_resolutions
        .insert(p3, ResolvedName::Error);
    ctx.in_progress.path_resolutions.insert(
        p4,
        ResolvedName::ScriptProperty {
            file: sf.file_id(db.db()),
            item_index: 0,
        },
    );

    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, p1), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, p2), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, p3), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, p4), None);

    let safe_cast = find_expr(&ctx, |e| matches!(e, Expr::Cast { safe: true, .. }));
    let unsafe_cast = find_expr(&ctx, |e| matches!(e, Expr::Cast { safe: false, .. }));
    let safe_call = find_expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    let not_null = find_expr(&ctx, |e| matches!(e, Expr::NotNullAssert(_)));
    let literal = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let x_accesses = find_all_field_accesses(&ctx, "x");
    assert_eq!(x_accesses.len(), 2);

    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, safe_cast), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, unsafe_cast), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, safe_call), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, not_null), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, literal), None);
    // FieldAccess off a safe cast and off a call cannot produce a narrow target.
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, x_accesses[0]), None);
    assert_eq!(resolve_narrow_target::<StubWalk>(&ctx, x_accesses[1]), None);
}

#[test]
fn qualified_safe_call_not_null_and_parenthesized_chains_share_canonical_key() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Leaf { val v: Any? = null }\n\
         class Mid { val leaf: Leaf? = null }\n\
         class Root { val mid: Mid? = null }\n\
         fun inspect(r: Root?) {\n\
             val plain = r.mid.leaf.v\n\
             val safe = r?.mid?.leaf?.v\n\
             val asserted = r!!.mid!!.leaf!!.v\n\
             val parens = ((r).mid).leaf.v\n\
         }\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, "inspect");
    let r_binding = binding_named(&ctx, "r");

    let expected = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Local(r_binding)),
        segments: Box::new([SmolStr::new("mid"), SmolStr::new("leaf"), SmolStr::new("v")]),
    };

    let v_accesses = find_all_field_accesses(&ctx, "v");
    assert_eq!(v_accesses.len(), 4);
    for (idx, &access) in v_accesses.iter().enumerate() {
        assert_eq!(
            resolve_narrow_target::<StubWalk>(&ctx, access),
            Some(expected.clone()),
            "mismatch at v_accesses[{idx}]"
        );
    }

    // Passing the outer `Expr::SafeCall` itself returns None, while `place_read` recovers it.
    let safe_calls =
        crate::common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    assert!(!safe_calls.is_empty());
    let outermost_safe = *safe_calls.last().expect("expected safe call");
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, outermost_safe),
        None
    );
    let unwrapped = place_read(&ctx.bwsm.body, outermost_safe);
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, unwrapped),
        Some(expected)
    );
}

#[test]
fn qualified_chains_starting_at_this_implicit_it_and_object_classifier() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Inner { val text: Any? = null }\n\
         object Obj { val inner: Inner? = null }\n\
         class Holder {\n\
             val inner: Inner? = null\n\
             fun runAll() {\n\
                 val a = this.inner.text\n\
                 val b = this!!.inner.text\n\
                 val c = Obj.inner\n\
                 val d = Obj.inner.text\n\
                 val lam = { it.inner.text }\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "Holder", "runAll");
    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let obj_tid = resolve_class(db.db(), "demo", "Obj");
    let holder_ty = class_ty(db.db(), "demo", "Holder", Nullability::NotNull);

    let lambdas = find_all_lambdas(&ctx);
    assert_eq!(lambdas.len(), 1);
    attach_implicit_it(&mut ctx, lambdas[0], Some(holder_ty));

    let text_accesses = find_all_field_accesses(&ctx, "text");
    assert_eq!(text_accesses.len(), 4);
    let inner_accesses = find_all_field_accesses(&ctx, "inner");
    assert_eq!(inner_accesses.len(), 5);

    // `this.inner.text` and `this!!.inner.text` yield the same qualified target.
    let expected_this_chain = NarrowTarget::Qualified {
        root: Box::new(NarrowRoot::Property {
            receiver: PropertyReceiver::Dispatch(holder_tid),
            name: SmolStr::new("inner"),
        }),
        segments: Box::new([SmolStr::new("text")]),
    };
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, text_accesses[0]),
        Some(expected_this_chain.clone())
    );
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, text_accesses[1]),
        Some(expected_this_chain)
    );

    let obj_paths: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == "Obj" => Some(id),
            _ => None,
        })
        .collect();
    for obj_path in obj_paths {
        ctx.in_progress
            .path_resolutions
            .insert(obj_path, ResolvedName::Type(obj_tid));
    }

    // `Obj.inner` collapses `Receiver(Dispatch(Obj)) + ["inner"]` into `Property`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, inner_accesses[2]),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(obj_tid),
            name: SmolStr::new("inner"),
        })
    );
    // `Obj.inner.text` has `Property { Dispatch(Obj), "inner" }` as its root.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, text_accesses[2]),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Property {
                receiver: PropertyReceiver::Dispatch(obj_tid),
                name: SmolStr::new("inner"),
            }),
            segments: Box::new([SmolStr::new("text")]),
        })
    );

    // `it.inner.text` roots at `NarrowRoot::ImplicitIt`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, text_accesses[3]),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::ImplicitIt(ParameterlessLambda::Own(lambdas[0]))),
            segments: Box::new([SmolStr::new("inner"), SmolStr::new("text")]),
        })
    );
}

#[test]
fn java_getter_property_keeps_written_kotlin_property_name() {
    let (db, _java_sf, kt_sf) = kotlin_with_java_fixture(
        "package interop;\n\
         public record JavaRec(String label) {}\n\
         public class JavaBean {\n\
             public String rawField;\n\
         }\n",
        "package app\n\
         import interop.JavaBean\n\
         import interop.JavaRec\n\
         class KtSub : JavaBean() {\n\
             fun readBoth(r: JavaRec) {\n\
                 val a = label\n\
                 val b = rawField\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), kt_sf, "app", "KtSub", "readBoth");
    let rec_tid = resolve_class(db.db(), "interop", "JavaRec");
    let bean_tid = resolve_class(db.db(), "interop", "JavaBean");
    let sub_tid = resolve_class(db.db(), "app", "KtSub");
    let rec_method_idx = ctx
        .type_decl(rec_tid)
        .members(db.db())
        .iter()
        .find(|m| {
            m.name.as_str() == "label"
                && matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Method { .. }
                )
        })
        .expect("record accessor method")
        .member_index;
    let field_idx = member_index_named(db.db(), bean_tid, "rawField");

    let label_path = find_path(&ctx, "label");
    let field_path = find_path(&ctx, "rawField");
    ctx.in_progress.path_resolutions.insert(
        label_path,
        ResolvedName::Member {
            owner: rec_tid,
            member_index: rec_method_idx,
        },
    );
    ctx.in_progress.path_resolutions.insert(
        field_path,
        ResolvedName::Member {
            owner: bean_tid,
            member_index: field_idx,
        },
    );

    // Java direct read accessor method retains its written Kotlin property name `"label"`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, label_path),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(rec_tid),
            name: SmolStr::new("label"),
        })
    );
    // Java field uses its declared field name `"rawField"`.
    assert_eq!(
        resolve_narrow_target::<StubWalk>(&ctx, field_path),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Dispatch(sub_tid),
            name: SmolStr::new("rawField"),
        })
    );
}

#[test]
fn resolve_fact_target_follows_stable_aliases_and_property_accessor_receiver() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Box { val inner: Any? = null }\n\
         fun aliasChain(orig: Box) {\n\
             val copy1 = orig\n\
             val copy2 = copy1\n\
             val r1 = copy2\n\
             val r2 = copy2.inner\n\
             val r3 = 123\n\
         }\n\
         val Box.extProp: Any?\n\
             get() = this.inner\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, "aliasChain");
    let orig_b = binding_named(&ctx, "orig");
    let copy1_b = binding_named(&ctx, "copy1");
    let copy2_b = binding_named(&ctx, "copy2");

    ctx.refinements
        .alias(&NarrowTarget::Local(copy1_b), &NarrowTarget::Local(orig_b));
    ctx.refinements
        .alias(&NarrowTarget::Local(copy2_b), &NarrowTarget::Local(copy1_b));

    let copy2_paths = find_all_paths(&ctx, "copy2");
    assert_eq!(copy2_paths.len(), 2);
    let inner_access = find_field_access(&ctx, "inner");
    let literal = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, copy2_paths[0]),
        Some(NarrowTarget::Local(orig_b))
    );
    assert_eq!(
        resolve_fact_target::<StubWalk>(&ctx, inner_access),
        Some(NarrowTarget::Qualified {
            root: Box::new(NarrowRoot::Local(orig_b)),
            segments: Box::new([SmolStr::new("inner")]),
        })
    );
    assert_eq!(resolve_fact_target::<StubWalk>(&ctx, literal), None);

    // Extension property getter's `this.inner` targets `PropertyReceiver::Extension`.
    let getter_ctx = top_level_property_accessor_context(db.db(), sf, "extProp", false);
    let getter_inner = find_field_access(&getter_ctx, "inner");
    assert_eq!(
        resolve_fact_target::<StubWalk>(&getter_ctx, getter_inner),
        Some(NarrowTarget::Property {
            receiver: PropertyReceiver::Extension(getter_ctx.func),
            name: SmolStr::new("inner"),
        })
    );
}
