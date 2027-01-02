// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edits that shift, reuse or rebound the owner of a method type parameter.

use super::{assert_files_edit, assert_java_edit, assert_kotlin_edit};

const GENERIC_PRELUDE: &str = "class P { int v() { return 1; } } class Q {}";

fn generic_class(members: &str) -> String {
    format!("{GENERIC_PRELUDE} class A {{ {members} }}")
}

/// Inserting a member ahead of a generic method shifts the
/// `member_index` that keys its type-parameter owner, and removing it
/// shifts the key back. A caller reads the bound through the owner.
#[test]
fn generic_method_shifted_by_inserted_and_removed_member() {
    let plain =
        generic_class("<T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }");
    let padded = generic_class(
        "void pad() {} <T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }",
    );
    let (before, after) = assert_java_edit("generic method shifted by an insert", &plain, &padded);
    assert!(
        before
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=0)")),
        "expected MethodTypeParams at member=0 before shift: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=1)")),
        "expected MethodTypeParams at member=1 after shift: {after:#?}"
    );
    assert_java_edit("generic method shifted by a removal", &padded, &plain);
}

/// A same-named overload inserted ahead of a generic method takes over its
/// `(member_index, name)` slot, so the interned owner is the same one the
/// old method had, now with a different bound: a `type_decl` that
/// backdated across the edit would serve `P`'s members for `Q`'s bound.
#[test]
fn generic_method_slot_reused_by_same_named_overload() {
    let single =
        generic_class("<T extends P> T pick(T t) { return t; } int f(P p) { return pick(p).v(); }");
    let overloaded = generic_class(
        "<T extends Q> T pick(int tag, T t) { return t; } \
         <T extends P> T pick(T t) { return t; } \
         int f(P p) { return pick(p).v(); } \
         Q g(Q q) { return pick(1, q); }",
    );
    let (before, after) = assert_java_edit("overload takes the slot", &single, &overloaded);
    assert!(
        before
            .iter()
            .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[P@")),
        "expected pick at member=0 bounded by P before overload: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[Q@")),
        "expected pick at member=0 bounded by Q after overload: {after:#?}"
    );
    assert_java_edit("overload gives the slot back", &overloaded, &single);
}

/// Editing the bound in place keeps the owner's key and changes only what
/// it bounds: member access on the parameter and the check of an argument
/// against it both flip between clean and reported.
#[test]
fn generic_method_bound_changed() {
    let members = |bound: &str| {
        generic_class(&format!(
            "<T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} \
             P f(P p) {{ return id(p); }}"
        ))
    };
    let (before, after) = assert_java_edit("bound P to Q", &members("P"), &members("Q"));
    assert!(
        before
            .iter()
            .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[P@")),
        "expected use bounded by P before edit: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[Q@")),
        "expected use bounded by Q after edit: {after:#?}"
    );
    assert_java_edit("bound Q to P", &members("Q"), &members("P"));
}

/// The same bound edit seen by a caller in another file, which reads the
/// owner only through the other file's memoized declaration.
#[test]
fn generic_method_bound_changed_across_files() {
    let declaring = |bound: &str| {
        format!(
            "class P {{ int v() {{ return 1; }} }} class Q {{}} \
             class A {{ <T extends {bound}> T id(T t) {{ return t; }} }}"
        )
    };
    let caller = "class B { int f(P p) { return new A().id(p).v(); } }";
    let before_a = declaring("P");
    let after_a = declaring("Q");
    let (before, after) = assert_files_edit(
        "cross-file bound P to Q",
        &[("src/A.java", &before_a), ("src/B.java", caller)],
        &[("src/A.java", &after_a), ("src/B.java", caller)],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[P@")),
        "expected cross-file MethodTypeParams bounded by P: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[Q@")),
        "expected cross-file MethodTypeParams bounded by Q: {after:#?}"
    );
    assert_files_edit(
        "cross-file bound Q to P",
        &[("src/A.java", &after_a), ("src/B.java", caller)],
        &[("src/A.java", &before_a), ("src/B.java", caller)],
    );
}

/// A method of a class declared inside a body has no item-tree location,
/// so its type parameters are owned by `InnerMethodTypeParams`, keyed by
/// the class's origin and the method's member index.
#[test]
fn inner_class_generic_method_shifted_and_bound_changed() {
    let local = |pad: &str, bound: &str| {
        format!(
            "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
             class L {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} }} \
             return new L().id(p).v(); }} }}"
        )
    };
    let (before_local, after_local) = assert_java_edit(
        "local class method shifted",
        &local("", "P"),
        &local("void pad() {}", "P"),
    );
    assert!(
        before_local
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=0)")),
        "expected InnerMethodTypeParams(Local) at member=0: {before_local:#?}"
    );
    assert!(
        after_local
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=1)")),
        "expected InnerMethodTypeParams(Local) at member=1: {after_local:#?}"
    );
    let (before_local_bound, after_local_bound) = assert_java_edit(
        "local class method bound changed",
        &local("void pad() {}", "P"),
        &local("void pad() {}", "Q"),
    );
    assert!(
        before_local_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Local(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"P\"")
        }),
        "expected local class inner_bounds to contain P before edit: {before_local_bound:#?}"
    );
    assert!(
        after_local_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Local(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"Q\"")
        }),
        "expected local class inner_bounds to contain Q after edit: {after_local_bound:#?}"
    );
    let anonymous = |pad: &str, bound: &str| {
        format!(
            "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
             return new Object() {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} }}.id(p).v(); }} }}"
        )
    };
    let (before_anon, after_anon) = assert_java_edit(
        "anonymous class method shifted",
        &anonymous("", "P"),
        &anonymous("void pad() {}", "P"),
    );
    assert!(
        before_anon
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=0)")),
        "expected InnerMethodTypeParams(Anonymous) at member=0: {before_anon:#?}"
    );
    assert!(
        after_anon
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=1)")),
        "expected InnerMethodTypeParams(Anonymous) at member=1: {after_anon:#?}"
    );
    let (before_anon_bound, after_anon_bound) = assert_java_edit(
        "anonymous class method bound changed",
        &anonymous("void pad() {}", "P"),
        &anonymous("void pad() {}", "Q"),
    );
    assert!(
        before_anon_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"P\"")
        }),
        "expected anonymous class inner_bounds to contain P before edit: {before_anon_bound:#?}"
    );
    assert!(
        after_anon_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"Q\"")
        }),
        "expected anonymous class inner_bounds to contain Q after edit: {after_anon_bound:#?}"
    );
}

/// An expression-bodied Kotlin function stores its inferred return type,
/// which holds the type parameter of the function itself.
#[test]
fn kotlin_generic_function_shifted_and_bound_changed() {
    let source = |pad: &str, bound: &str| {
        format!(
            "open class P {{ fun v() = 1 }}\n\
             open class Q\n\
             {pad}\n\
             fun <T : {bound}> use(t: T) = t.v()\n\
             fun <T : {bound}> id(t: T) = t\n\
             fun f(p: P) = id(p).v()\n"
        )
    };
    let (before_shift, after_shift) = assert_kotlin_edit(
        "kotlin function shifted by an insert",
        &source("", "P"),
        &source("fun pad() {}", "P"),
    );
    assert!(
        before_shift
            .iter()
            .any(|s| s.starts_with("inferred return ")
                && s.contains("MethodTypeParams")
                && s.contains("/ id #0")),
        "expected Kotlin fn_inferred_return_type to store TypeParam for id: {before_shift:#?}"
    );
    assert!(
        after_shift.iter().any(|s| s.starts_with("inferred return ")
            && s.contains("top_level=4")
            && s.contains("/ id #0")),
        "expected Kotlin id top_level to shift to 4: {after_shift:#?}"
    );
    assert_kotlin_edit(
        "kotlin function shifted by a removal",
        &source("fun pad() {}", "P"),
        &source("", "P"),
    );
    let (before_bound, after_bound) = assert_kotlin_edit(
        "kotlin function bound changed",
        &source("fun pad() {}", "P"),
        &source("fun pad() {}", "Q"),
    );
    assert!(
        before_bound.iter().any(|s| {
            s.starts_with("inferred return ") && s.contains("/ id #0") && s.contains("bounds=[P@")
        }),
        "expected Kotlin id return type bounded by P: {before_bound:#?}"
    );
    assert!(
        after_bound.iter().any(|s| {
            s.starts_with("inferred return ") && s.contains("/ id #0") && s.contains("bounds=[Q@")
        }),
        "expected Kotlin id return type bounded by Q: {after_bound:#?}"
    );
}

/// Renaming a generic method changes the `FqName` segment of its interned
/// `MethodTypeParams` owner while keeping its `(file, top_level, nesting,
/// member_index)` location; incremental edits must match a fresh database
/// across the rename and when renamed back.
#[test]
fn generic_method_renamed() {
    let source = |decl_name: &str, call_name: &str| {
        generic_class(&format!(
            "<T extends P> T {decl_name}(T t) {{ return t; }} \
             int f(P p) {{ return {call_name}(p).v(); }}"
        ))
    };
    let original = source("id", "id");
    let renamed = source("keep", "keep");
    let (before, after) = assert_java_edit("generic method renamed", &original, &renamed);
    assert!(
        before
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=0) / id #0")),
        "expected MethodTypeParams / id #0 before rename: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=0) / keep #0")),
        "expected MethodTypeParams / keep #0 after rename: {after:#?}"
    );
    assert!(
        !after.iter().any(|s| s.contains("member=0) / id #0")),
        "stale owner / id #0 must not survive rename: {after:#?}"
    );
    assert_java_edit("generic method renamed back", &renamed, &original);
}

/// A generic method of a Kotlin object expression uses
/// `InnerMethodTypeParams(Anonymous(..), member_index)`: inserting a sibling
/// property shifts its collector slot, and editing its declared bound updates
/// `inner_bounds` and caller/body diagnostics identically to a fresh database.
#[test]
fn kotlin_object_expression_generic_method_shifted_and_bound_changed() {
    let source = |pad: &str, bound: &str| {
        format!(
            "open class P {{ fun v(): Int = 1 }}\n\
             open class Q\n\
             fun run(p: P): Int {{\n\
                 val obj = object {{\n\
                     {pad}\n\
                     fun <T : {bound}> use(t: T): Int = t.v()\n\
                     fun <T : {bound}> id(t: T): T = t\n\
                 }}\n\
                 return obj.id(p).v()\n\
             }}\n"
        )
    };
    let (before_shift, after_shift) = assert_kotlin_edit(
        "kotlin object-expression generic method shifted",
        &source("", "P"),
        &source("val pad: Int = 0", "P"),
    );
    assert!(
        before_shift
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("member=0) / use #0")),
        "expected InnerMethodTypeParams(Anonymous) at member=0 before shift: {before_shift:#?}"
    );
    assert!(
        after_shift
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("member=1) / use #0")),
        "expected InnerMethodTypeParams(Anonymous) at member=1 after shift: {after_shift:#?}"
    );
    assert_kotlin_edit(
        "kotlin object-expression generic method unshifted",
        &source("val pad: Int = 0", "P"),
        &source("", "P"),
    );

    let (before_bound, after_bound) = assert_kotlin_edit(
        "kotlin object-expression generic method bound changed",
        &source("val pad: Int = 0", "P"),
        &source("val pad: Int = 0", "Q"),
    );
    assert!(
        before_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"P\"")
        }),
        "expected Kotlin object inner_bounds to contain P before edit: {before_bound:#?}"
    );
    assert!(
        after_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"Q\"")
        }),
        "expected Kotlin object inner_bounds to contain Q after edit: {after_bound:#?}"
    );
    assert_kotlin_edit(
        "kotlin object-expression generic method bound restored",
        &source("val pad: Int = 0", "Q"),
        &source("val pad: Int = 0", "P"),
    );
}

/// A body-only edit in the declaring file backdates both `type_decl` and a
/// cross-file caller's `vlie_inference_bodies::inference` memo (0 re-executions); adding
/// a member to an unrelated class in the declaring file changes its `ItemTree`
/// yet backdates `MethodTypeParamsDecl` so a tracked `type_decl` reader does
/// not re-execute; and editing the method's declared bound invalidates both
/// the `type_decl` reader and the cross-file caller's inference.
#[test]
fn generic_method_caller_backdates_on_unrelated_edit_and_recomputes_on_bound_edit() {
    use std::sync::Arc;
    use vlie_salsa::Language;
    use vlie_test_mocks::TestDb;

    #[salsa::tracked(returns(clone))]
    fn method_type_param_summary<'db>(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
    ) -> std::sync::Arc<[vlie_declaration_types::TypeParamDecl]> {
        vlie_declaration_index::type_decl(db, owner).type_params(db)
    }

    let bound_names = |tps: &[vlie_declaration_types::TypeParamDecl]| -> Vec<String> {
        tps.iter()
            .flat_map(|tp| tp.bounds.iter())
            .filter_map(|b| match b.unannotated() {
                vlie_item_tree::TypeRef::Named { name, .. } => Some(name.as_str().to_string()),
                _ => None,
            })
            .collect()
    };

    let declaring = |bound: &str, body_val: u32, extra_class: &str| {
        format!(
            "class P {{ int v() {{ return 1; }} }}\n\
             class Q {{}}\n\
             class A {{\n\
                 <T extends {bound}> T id(T t) {{ return t; }}\n\
                 int other() {{ return {body_val}; }}\n\
             }}\n\
             {extra_class}\n"
        )
    };
    let caller = "class B { int f(P p) { return new A().id(p).v(); } }\n";

    let initial_a = declaring("P", 1, "class Unrelated { void x() {} }");
    let body_only_a = declaring("P", 2, "class Unrelated { void x() {} }");
    let unrelated_class_a = declaring("P", 2, "class Unrelated { void x() {} void y() {} }");
    let rebound_a = declaring("Q", 2, "class Unrelated { void x() {} void y() {} }");

    // Verify incremental-vs-fresh equivalence for both meaning-preserving edits.
    assert_files_edit(
        "body-only edit in declaring file keeps cross-file caller equal to fresh",
        &[("src/A.java", &initial_a), ("src/B.java", caller)],
        &[("src/A.java", &body_only_a), ("src/B.java", caller)],
    );
    assert_files_edit(
        "unrelated class edit in declaring file keeps cross-file caller equal to fresh",
        &[("src/A.java", &body_only_a), ("src/B.java", caller)],
        &[("src/A.java", &unrelated_class_a), ("src/B.java", caller)],
    );

    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (a_sf, a_file) = db.add_file_at("src/A.java", &initial_a, Language::Java);
    let (b_sf, b_file) = db.add_file_at("src/B.java", caller, Language::Java);
    db.seal_workspace();

    fn b_func<'db>(
        db: &'db dyn vlie_salsa::Db,
        b_file: vlie_salsa::FileId,
    ) -> vlie_hir_queries::FunctionLoc<'db> {
        vlie_hir_queries::FunctionLoc::of_member(
            db,
            b_file,
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        )
    }
    fn id_owner<'db>(
        db: &'db dyn vlie_salsa::Db,
        a_file: vlie_salsa::FileId,
    ) -> vlie_salsa::TypeId<'db> {
        vlie_declaration_index::source_method_type_param_owner(
            db,
            a_file,
            &vlie_declaration_types::ItemLoc::top_level(2),
            0,
            "id",
        )
    }
    let count_execs = |needle: &str| {
        logs.lock().as_ref().map_or(0, |entries| {
            entries
                .iter()
                .filter(|line| line.contains("WillExecute") && line.contains(needle))
                .count()
        })
    };
    let take_exec_counts = || {
        let inf = count_execs("inference_acyclic(") + count_execs("inference_cyclic(");
        let bounds = count_execs("method_type_param_summary(");
        *logs.lock() = None;
        (inf, bounds)
    };

    // Initial warm run: both caller inference and type-param summary execute once.
    *logs.lock() = Some(Vec::new());
    {
        let owner = id_owner(db.db(), a_file);
        assert!(matches!(
            owner.origin(db.db()),
            vlie_salsa::DeclOrigin::MethodTypeParams { .. }
        ));
        let params = method_type_param_summary(db.db(), owner);
        assert_eq!(bound_names(&params), vec!["P"]);
        let initial_res = vlie_inference_bodies::inference(db.db(), b_func(db.db(), b_file));
        assert!(initial_res.diagnostics.is_empty());
        assert_eq!(
            take_exec_counts(),
            (1, 1),
            "initial run must execute caller inference and type-param summary once each"
        );
    }

    // 1. Body-only edit in `A.other()`: `ItemTree` and `type_decl` backdate, so
    //    neither `B.f` inference nor `method_type_param_summary` re-executes.
    db.set_file_text(a_sf, &body_only_a);
    *logs.lock() = Some(Vec::new());
    {
        let owner = id_owner(db.db(), a_file);
        let params = method_type_param_summary(db.db(), owner);
        assert_eq!(bound_names(&params), vec!["P"]);
        let res = vlie_inference_bodies::inference(db.db(), b_func(db.db(), b_file));
        assert!(res.diagnostics.is_empty());
        assert_eq!(
            take_exec_counts(),
            (0, 0),
            "body-only edit in declaring file must backdate both caller inference and type-param summary"
        );
    }

    // 2. Declaration edit to an unrelated class in A.java: `ItemTree` changes,
    //    `type_decl(id_owner)` re-runs and backdates via `MethodTypeParamsDecl`
    //    structural equality, so `method_type_param_summary` executes 0 times.
    db.set_file_text(a_sf, &unrelated_class_a);
    *logs.lock() = Some(Vec::new());
    {
        let owner = id_owner(db.db(), a_file);
        let params = method_type_param_summary(db.db(), owner);
        assert_eq!(bound_names(&params), vec!["P"]);
        let (_, bound_execs) = take_exec_counts();
        assert_eq!(
            bound_execs, 0,
            "unrelated class edit must backdate MethodTypeParamsDecl so type-param summary does not re-execute"
        );
    }

    // 3. Changing `id`'s declared bound from `P` to `Q` invalidates `type_decl`
    //    and re-executes both `method_type_param_summary` and `B.f` inference.
    db.set_file_text(a_sf, &rebound_a);
    *logs.lock() = Some(Vec::new());
    {
        let owner = id_owner(db.db(), a_file);
        let params = method_type_param_summary(db.db(), owner);
        assert_eq!(bound_names(&params), vec!["Q"]);
        let after_rebound = vlie_inference_bodies::inference(db.db(), b_func(db.db(), b_file));
        assert_eq!(
            take_exec_counts(),
            (1, 1),
            "bound edit in declaring file must re-execute both caller inference and type-param summary"
        );
        assert!(
            !after_rebound.diagnostics.is_empty()
                || !vlie_analysis::all_diagnostics(db.db(), b_sf).is_empty(),
            "bound edit from P to Q must report a diagnostic on B.f"
        );
    }
}
