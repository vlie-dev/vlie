// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `setter_access::check` initializer rules (`init`, constructors,
//! accessors, methods, delegates) and local/anonymous class properties.

use vlie_core::{KotlinCompilerVersion, KotlinVersion};
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{
    Expr, FunctionLoc, InnerClass, InnerMember, InnerStep, anonymous_class_type_id,
    local_class_type_id, local_or_anon_members,
};
use vlie_inference_candidate_mapping::setter_access::{Write, check};
use vlie_item_tree::MemberItem;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;

use crate::common::{
    add_kotlin_stdlib_stubs, context_for, find_all_exprs_sorted, member_index_named, resolve_class,
};

use super::{assign_target, context_for_loc, set_kotlin_versions};

fn local_member_index(db: &dyn vlie_salsa::Db, owner: vlie_salsa::TypeId<'_>, name: &str) -> u32 {
    let members = local_or_anon_members(db, owner).expect("local/anon members");
    members
        .iter()
        .enumerate()
        .find_map(|(idx, member)| match member {
            MemberItem::Property(p) if p.name.as_str() == name => Some(idx as u32),
            MemberItem::Field(f) if f.name.as_str() == name => Some(idx as u32),
            MemberItem::EnumConstant(e) if e.name.as_str() == name => Some(idx as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected local/anon member `{name}`"))
}

#[test]
fn check_allows_uninitialized_val_in_class_init_via_bare_and_this_only() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Sample {\n\
             val uninit: Int\n\
             init {\n\
                 uninit = 1\n\
                 this.uninit = 2\n\
                 val other = Sample()\n\
                 other.uninit = 3\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let sample = resolve_class(d, "p", "Sample");
    let uninit_idx = member_index_named(d, sample, "uninit");
    let init_loc = FunctionLoc::class_init(d, sf.file_id(d), ItemLoc::top_level(0));
    let mut ctx = context_for_loc(d, sf, init_loc);
    let assigns = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Assign { .. }));
    assert_eq!(assigns.len(), 3);

    let targets: Vec<_> = assigns
        .iter()
        .map(|&id| match ctx.bwsm.body.exprs[id] {
            Expr::Assign { target, .. } => target,
            _ => unreachable!(),
        })
        .collect();

    // 1. Bare `uninit = 1` in init -> allowed for flow analysis.
    ctx.in_progress.path_resolutions.insert(
        targets[0],
        ResolvedName::Member {
            owner: sample,
            member_index: uninit_idx,
        },
    );
    check(&mut ctx, targets[0], Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 2. `this.uninit = 2` in init -> allowed.
    ctx.in_progress
        .field_resolutions
        .insert(targets[1], Some((sample, uninit_idx)));
    check(&mut ctx, targets[1], Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // 3. `other.uninit = 3` in init -> receiver is not `this`, reports KValReassignment.
    ctx.in_progress
        .field_resolutions
        .insert(targets[2], Some((sample, uninit_idx)));
    check(&mut ctx, targets[2], Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["uninit"]);
}

#[test]
fn check_rejects_already_initialized_delegated_and_ctor_param_vals_in_class_init() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Del {\n\
             operator fun getValue(t: Any?, p: Any?): Int = 0\n\
         }\n\
         class HasValues(val ctorVal: Int) {\n\
             val initVal: Int = 1\n\
             val delVal: Int by Del()\n\
             init {\n\
                 ctorVal = 2\n\
                 initVal = 3\n\
                 delVal = 4\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let cls = resolve_class(d, "p", "HasValues");
    let ctor_idx = member_index_named(d, cls, "ctorVal");
    let init_idx = member_index_named(d, cls, "initVal");
    let del_idx = member_index_named(d, cls, "delVal");
    let init_loc = FunctionLoc::class_init(d, sf.file_id(d), ItemLoc::top_level(1));
    let mut ctx = context_for_loc(d, sf, init_loc);
    let assigns = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Assign { .. }));
    assert_eq!(assigns.len(), 3);

    for (assign_id, (prop_idx, expected_name)) in assigns.into_iter().zip([
        (ctor_idx, "ctorVal"),
        (init_idx, "initVal"),
        (del_idx, "delVal"),
    ]) {
        let Expr::Assign { target, .. } = ctx.bwsm.body.exprs[assign_id] else {
            unreachable!()
        };
        ctx.in_progress.diagnostics.clear();
        ctx.in_progress.path_resolutions.insert(
            target,
            ResolvedName::Member {
                owner: cls,
                member_index: prop_idx,
            },
        );
        check(&mut ctx, target, Write::Assign);
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KValReassignment
        );
        assert_eq!(
            ctx.in_progress.diagnostics[0].args.as_ref(),
            &[expected_name]
        );
    }
}

#[test]
fn check_rejects_uninitialized_val_in_method_accessor_and_subclass_init_but_allows_secondary_ctor()
{
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             val baseVal: Int\n\
             val computed: Int\n\
                 get() {\n\
                     baseVal = 1\n\
                     return 0\n\
                 }\n\
             constructor() {\n\
                 baseVal = 2\n\
             }\n\
             fun mutate() {\n\
                 baseVal = 3\n\
             }\n\
         }\n\
         class Sub : Base() {\n\
             init {\n\
                 baseVal = 4\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let base = resolve_class(d, "p", "Base");
    let base_val_idx = member_index_named(d, base, "baseVal");
    let computed_idx = member_index_named(d, base, "computed");
    let mutate_idx = member_index_named(d, base, "mutate");
    let ctor_idx = member_index_named(d, base, "<init>");

    // 1. Getter accessor -> is_accessor is true -> KValReassignment.
    let getter_loc =
        FunctionLoc::accessor(d, sf.file_id(d), ItemLoc::top_level(0), computed_idx, false);
    let mut getter_ctx = context_for_loc(d, sf, getter_loc);
    let getter_target = assign_target(&getter_ctx);
    getter_ctx.in_progress.path_resolutions.insert(
        getter_target,
        ResolvedName::Member {
            owner: base,
            member_index: base_val_idx,
        },
    );
    check(&mut getter_ctx, getter_target, Write::Assign);
    assert_eq!(getter_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        getter_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );

    // 2. Secondary constructor -> not a method or accessor -> allowed for flow analysis.
    let ctor_loc = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(0), ctor_idx);
    let mut ctor_ctx = context_for_loc(d, sf, ctor_loc);
    let ctor_target = assign_target(&ctor_ctx);
    ctor_ctx.in_progress.path_resolutions.insert(
        ctor_target,
        ResolvedName::Member {
            owner: base,
            member_index: base_val_idx,
        },
    );
    check(&mut ctor_ctx, ctor_target, Write::Assign);
    assert!(ctor_ctx.in_progress.diagnostics.is_empty());

    // 3. Regular member function -> is_function is true -> KValReassignment.
    let mut method_ctx = context_for(d, sf, 0, mutate_idx);
    let method_target = assign_target(&method_ctx);
    method_ctx.in_progress.path_resolutions.insert(
        method_target,
        ResolvedName::Member {
            owner: base,
            member_index: base_val_idx,
        },
    );
    check(&mut method_ctx, method_target, Write::Assign);
    assert_eq!(method_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        method_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );

    // 4. Subclass init assigning superclass val -> initialized_class != Some(base) -> KValReassignment.
    let sub_init = FunctionLoc::class_init(d, sf.file_id(d), ItemLoc::top_level(1));
    let mut sub_ctx = context_for_loc(d, sf, sub_init);
    let sub_target = assign_target(&sub_ctx);
    sub_ctx.in_progress.path_resolutions.insert(
        sub_target,
        ResolvedName::Member {
            owner: base,
            member_index: base_val_idx,
        },
    );
    check(&mut sub_ctx, sub_target, Write::Assign);
    assert_eq!(sub_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        sub_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
}

#[test]
fn check_handles_local_class_vals_inits_lateinit_and_private_setters() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun host() {\n\
             class Local {\n\
                 val uninit: Int\n\
                 val fixed: Int = 1\n\
                 lateinit val late: String\n\
                 var secret: Int = 0\n\
                     private set\n\
                 private var bothPrivate: Int = 0\n\
                     private set\n\
                 init {\n\
                     uninit = 1\n\
                     fixed = 2\n\
                 }\n\
                 fun inside() {\n\
                     secret = 3\n\
                     uninit = 4\n\
                 }\n\
             }\n\
             val l = Local()\n\
             l.secret = 5\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host_loc = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(0), 0);
    let host_body = vlie_hir_queries::function_body(d, host_loc);
    let local_tid = local_class_type_id(d, &host_body.body, host_loc, 0).expect("local TypeId");
    let uninit_idx = local_member_index(d, local_tid, "uninit");
    let fixed_idx = local_member_index(d, local_tid, "fixed");
    let late_idx = local_member_index(d, local_tid, "late");
    let secret_idx = local_member_index(d, local_tid, "secret");
    let both_priv_idx = local_member_index(d, local_tid, "bothPrivate");

    // 1. Local class `init`: uninit allowed, fixed rejected.
    let local_init = host_loc.child(
        d,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::ClassInit,
        },
    );
    let mut init_ctx = context_for_loc(d, sf, local_init);
    let init_assigns = find_all_exprs_sorted(&init_ctx, |e| matches!(e, Expr::Assign { .. }));
    assert_eq!(init_assigns.len(), 2);
    let Expr::Assign { target: t0, .. } = init_ctx.bwsm.body.exprs[init_assigns[0]] else {
        unreachable!()
    };
    let Expr::Assign { target: t1, .. } = init_ctx.bwsm.body.exprs[init_assigns[1]] else {
        unreachable!()
    };
    init_ctx.in_progress.path_resolutions.insert(
        t0,
        ResolvedName::Member {
            owner: local_tid,
            member_index: uninit_idx,
        },
    );
    check(&mut init_ctx, t0, Write::Assign);
    assert!(init_ctx.in_progress.diagnostics.is_empty());

    init_ctx.in_progress.path_resolutions.insert(
        t1,
        ResolvedName::Member {
            owner: local_tid,
            member_index: fixed_idx,
        },
    );
    check(&mut init_ctx, t1, Write::Assign);
    assert_eq!(init_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        init_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(
        init_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["fixed"]
    );

    // 2. Inside local class method: private set allowed, uninit val rejected.
    let local_method = host_loc.child(
        d,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let mut inside_ctx = context_for_loc(d, sf, local_method);
    let inside_assigns = find_all_exprs_sorted(&inside_ctx, |e| matches!(e, Expr::Assign { .. }));
    assert_eq!(inside_assigns.len(), 2);
    let Expr::Assign {
        target: s_target, ..
    } = inside_ctx.bwsm.body.exprs[inside_assigns[0]]
    else {
        unreachable!()
    };
    let Expr::Assign {
        target: u_target, ..
    } = inside_ctx.bwsm.body.exprs[inside_assigns[1]]
    else {
        unreachable!()
    };
    inside_ctx.in_progress.path_resolutions.insert(
        s_target,
        ResolvedName::Member {
            owner: local_tid,
            member_index: secret_idx,
        },
    );
    check(&mut inside_ctx, s_target, Write::Assign);
    assert!(inside_ctx.in_progress.diagnostics.is_empty());

    inside_ctx.in_progress.path_resolutions.insert(
        u_target,
        ResolvedName::Member {
            owner: local_tid,
            member_index: uninit_idx,
        },
    );
    check(&mut inside_ctx, u_target, Write::Assign);
    assert_eq!(inside_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        inside_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );

    // 3. Outside local class (in host()): secret reports KInvisibleSetter; bothPrivate suppressed; lateinit allowed; invalid index no-op.
    let mut host_ctx = context_for_loc(d, sf, host_loc);
    let ext_target = assign_target(&host_ctx);
    host_ctx
        .in_progress
        .field_resolutions
        .insert(ext_target, Some((local_tid, secret_idx)));
    check(&mut host_ctx, ext_target, Write::Assign);
    assert_eq!(host_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        host_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
    assert_eq!(
        host_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["secret", "private", "Local"]
    );

    host_ctx.in_progress.diagnostics.clear();
    host_ctx
        .in_progress
        .field_resolutions
        .insert(ext_target, Some((local_tid, both_priv_idx)));
    check(&mut host_ctx, ext_target, Write::Assign);
    assert!(host_ctx.in_progress.diagnostics.is_empty());

    host_ctx
        .in_progress
        .field_resolutions
        .insert(ext_target, Some((local_tid, late_idx)));
    check(&mut host_ctx, ext_target, Write::Assign);
    assert!(host_ctx.in_progress.diagnostics.is_empty());

    host_ctx
        .in_progress
        .field_resolutions
        .insert(ext_target, Some((local_tid, 999)));
    check(&mut host_ctx, ext_target, Write::Assign);
    assert!(host_ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_handles_anonymous_object_val_private_setter_and_local_since_kotlin() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_versions(
        &mut db,
        KotlinVersion::V2_0,
        Some(KotlinCompilerVersion::new(2, 0, 0)),
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun host() {\n\
             val o = object {\n\
                 val ro: Int = 1\n\
                 var hidden: Int = 2\n\
                     private set\n\
                 var gated: Int = 3\n\
                     @SinceKotlin(\"2.5\")\n\
                     set(v) {}\n\
             }\n\
             o.hidden = 4\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host_loc = FunctionLoc::of_member(d, sf.file_id(d), ItemLoc::top_level(0), 0);
    let anon_tid = anonymous_class_type_id(d, host_loc, 0);
    let ro_idx = local_member_index(d, anon_tid, "ro");
    let hidden_idx = local_member_index(d, anon_tid, "hidden");
    let gated_idx = local_member_index(d, anon_tid, "gated");

    let mut ctx = context_for_loc(d, sf, host_loc);
    let target = assign_target(&ctx);

    // Anonymous `val` -> KValReassignment on Assign, silent on Undecided.
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((anon_tid, ro_idx)));
    check(&mut ctx, target, Write::Undecided);
    assert!(ctx.in_progress.diagnostics.is_empty());
    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["ro"]);

    // Anonymous `private set` at kotlinc 2.0.0: Update silent, Assign reports KInvisibleSetter.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((anon_tid, hidden_idx)));
    check(&mut ctx, target, Write::Update);
    assert!(ctx.in_progress.diagnostics.is_empty());
    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );

    // Anonymous `@set:SinceKotlin("2.5")` at Kotlin 2.0 -> KUnresolvedReference.
    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((anon_tid, gated_idx)));
    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["gated"]);
}
