// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`single_write_analysis`] across Java and Kotlin bodies.

use rustc_hash::FxHashSet;
use vlie_cfg_queries::single_write_analysis;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, FunctionLoc, MemberId, function_body};
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

fn find_java_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    let funcs = collect_java_functions(db, sf);
    funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .map(|(_, loc)| *loc)
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("Java function `{suffix}` not found in {labels:?}");
        })
}

fn find_kotlin_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    let funcs = collect_kotlin_functions(db, sf);
    funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .map(|(_, loc)| *loc)
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("Kotlin function `{suffix}` not found in {labels:?}");
        })
}

fn binding_names<'db>(body: &Body<'db>, bindings: &FxHashSet<BindingId<'db>>) -> FxHashSet<String> {
    bindings
        .iter()
        .map(|b| body.bindings[*b].name.to_string())
        .collect()
}

fn field_names<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    fields: &FxHashSet<MemberId<'db>>,
) -> FxHashSet<String> {
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    fields
        .iter()
        .filter_map(|m| {
            let decl = type_decl_in(db, view, m.owner);
            decl.members(db)
                .iter()
                .find(|member| member.member_index == m.index)
                .map(|member| member.name.to_string())
        })
        .collect()
}

#[test]
fn bodyless_declarations_return_empty_single_write_results() {
    let (java_db, java_sf) = TestDb::single_java("abstract class A { abstract void m(int x); }");
    let java_func = find_java_func(&java_db, java_sf, ".m");
    let java_res = single_write_analysis(java_db.db(), java_func);
    assert!(java_res.single_write_locals.is_empty());
    assert!(java_res.single_write_fields.is_empty());

    let (kt_db, kt_sf) = TestDb::single_kotlin("interface I { fun m(x: Int) }");
    let kt_func = find_kotlin_func(&kt_db, kt_sf, ".m");
    let kt_res = single_write_analysis(kt_db.db(), kt_func);
    assert!(kt_res.single_write_locals.is_empty());
    assert!(kt_res.single_write_fields.is_empty());
}

#[test]
fn java_single_write_locals_branches_loops_try_finally_and_lambdas() {
    let src = r#"
class C {
    interface R { void run(); }
    void work() {}

    void locals(boolean cond, int untouchedParam, int reassignedParam) {
        reassignedParam = 1;
        int initOnce = 1;
        int initTwice = 1;
        initTwice = 2;

        int bothBranches;
        if (cond) {
            bothBranches = 1;
        } else {
            bothBranches = 2;
        }

        int oneBranch;
        if (cond) {
            oneBranch = 1;
        }

        int assignedInLoop;
        while (cond) {
            assignedInLoop = 1;
        }

        for (int loopIdx = 0; loopIdx < 3; loopIdx++) {
            int perIter = loopIdx;
        }

        int onlyFinally;
        try {
            work();
        } finally {
            onlyFinally = 1;
        }

        int tryAndFinally;
        try {
            tryAndFinally = 1;
        } finally {
            tryAndFinally = 2;
        }

        int tryAndCatch;
        try {
            tryAndCatch = 1;
        } catch (RuntimeException ex) {
            tryAndCatch = 2;
        }

        int capturedReadOnly = 10;
        int capturedWrittenInLambda = 20;
        R r = () -> {
            int insideLambda = capturedReadOnly;
            capturedWrittenInLambda = 30;
        };

        int capturedWrittenInAnon = 40;
        R anon = new R() {
            public void run() {
                capturedWrittenInAnon = 50;
            }
        };
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".locals");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let names = binding_names(&bwsm.body, &res.single_write_locals);

    for expected in [
        "cond",
        "untouchedParam",
        "initOnce",
        "bothBranches",
        "perIter",
        "onlyFinally",
        "ex",
        "capturedReadOnly",
        "insideLambda",
        "r",
        "anon",
    ] {
        assert!(
            names.contains(expected),
            "expected `{expected}` to be single-write, got {names:?}"
        );
    }

    for rejected in [
        "reassignedParam",
        "initTwice",
        "oneBranch",
        "assignedInLoop",
        "loopIdx",
        "tryAndFinally",
        "tryAndCatch",
        "capturedWrittenInLambda",
        "capturedWrittenInAnon",
    ] {
        assert!(
            !names.contains(rejected),
            "expected `{rejected}` NOT to be single-write, got {names:?}"
        );
    }
}

#[test]
fn java_single_write_fields_branches_loops_try_finally_and_lambdas() {
    let src = r#"
class C {
    interface R { void run(); }
    int once;
    int bothBranches;
    int oneBranch;
    int twice;
    int inLoop;
    int inDoWhileFalse;
    int inBreakLoop;
    int onlyFinally;
    int tryAndFinally;
    int inLambda;
    int incremented;

    void work() {}

    C(boolean cond) {
        this.once = 1;
        if (cond) {
            this.bothBranches = 1;
        } else {
            this.bothBranches = 2;
        }
        if (cond) {
            this.oneBranch = 1;
        }
        this.twice = 1;
        this.twice = 2;
        while (cond) {
            this.inLoop = 1;
        }
        do {
            this.inDoWhileFalse = 1;
        } while (false);
        while (true) {
            this.inBreakLoop = 1;
            break;
        }
        try {
            work();
        } finally {
            this.onlyFinally = 1;
        }
        try {
            this.tryAndFinally = 1;
        } finally {
            this.tryAndFinally = 2;
        }
        R r = () -> {
            this.inLambda = 1;
        };
        this.incremented++;
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".C");
    let res = single_write_analysis(db.db(), func);
    let fields = field_names(db.db(), sf, &res.single_write_fields);

    for expected in ["once", "bothBranches", "onlyFinally"] {
        assert!(
            fields.contains(expected),
            "expected field `{expected}` to be single-write, got {fields:?}"
        );
    }
    for rejected in [
        "oneBranch",
        "twice",
        "inLoop",
        "inDoWhileFalse",
        "inBreakLoop",
        "tryAndFinally",
        "inLambda",
        "incremented",
    ] {
        assert!(
            !fields.contains(rejected),
            "expected field `{rejected}` NOT to be single-write, got {fields:?}"
        );
    }
}

#[test]
fn field_store_does_not_count_when_rhs_diverges() {
    let src = r#"
class K {
    var assigned: Int = 0
    var diverged: Int = 0
    fun fail(): Nothing = throw RuntimeException()

    fun check(cond: Boolean) {
        assigned = 1
        if (cond) {
            diverged = fail()
        } else {
            diverged = 2
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = find_kotlin_func(&db, sf, ".check");
    let res = single_write_analysis(db.db(), func);
    let fields = field_names(db.db(), sf, &res.single_write_fields);

    assert!(fields.contains("assigned"));
    assert!(
        fields.contains("diverged"),
        "diverging branch never completes normally, so normal paths assign `diverged` once"
    );

    // When the RHS diverges unconditionally in a try/catch, the store inside
    // `try` never completes, so the catch path does not double-assign it, and
    // if catch does not assign it, it is not definitely written.
    let src2 = r#"
class K2 {
    var neverStored: Int = 0
    fun fail(): Nothing = throw RuntimeException()

    fun check() {
        try {
            neverStored = fail()
        } catch (e: RuntimeException) {
        }
    }
}
"#;
    let (mut db2, sf2) = TestDb::single_kotlin(src2);
    db2.seal_workspace();
    let func2 = find_kotlin_func(&db2, sf2, ".check");
    let res2 = single_write_analysis(db2.db(), func2);
    let fields2 = field_names(db2.db(), sf2, &res2.single_write_fields);
    assert!(
        !fields2.contains("neverStored"),
        "a store whose RHS diverges must not count as completed, got {fields2:?}"
    );
}

#[test]
fn kotlin_single_write_locals_and_properties_across_control_flow() {
    let src = r#"
class Box {
    operator fun plusAssign(x: Int) {}
}

class K {
    var propOnce: Int = 0
    var propTwice: Int = 0
    var propInLoop: Int = 0
    var propInBreakLoop: Int = 0
    var propInFinally: Int = 0

    fun work() {}

    fun check(cond: Boolean) {
        var initOnce = 1
        var reassigned = 1
        reassigned = 2

        var bothBranches: Int
        if (cond) {
            bothBranches = 1
        } else {
            bothBranches = 2
        }

        var oneBranch: Int
        if (cond) {
            oneBranch = 1
        }

        var loopVar: Int
        while (cond) {
            loopVar = 1
            var perIter = 1
        }

        var onlyFinally: Int
        try {
            work()
        } finally {
            onlyFinally = 1
        }

        var tryAndFinally: Int
        try {
            tryAndFinally = 1
        } finally {
            tryAndFinally = 2
        }

        var box = Box()
        box += 1

        var capturedWritten = 0
        val fn = {
            var lambdaLocal = 1
            capturedWritten = 2
        }

        propOnce = 1
        propTwice = 1
        propTwice = 2
        while (cond) {
            propInLoop = 1
        }
        while (true) {
            propInBreakLoop = 1
            break
        }
        try {
            work()
        } finally {
            propInFinally = 1
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = find_kotlin_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let locals = binding_names(&bwsm.body, &res.single_write_locals);
    let fields = field_names(db.db(), sf, &res.single_write_fields);

    for expected in [
        "cond",
        "initOnce",
        "bothBranches",
        "perIter",
        "onlyFinally",
        "box",
        "fn",
        "lambdaLocal",
    ] {
        assert!(
            locals.contains(expected),
            "expected Kotlin local `{expected}` to be single-write, got {locals:?}"
        );
    }
    for rejected in [
        "reassigned",
        "oneBranch",
        "loopVar",
        "tryAndFinally",
        "capturedWritten",
    ] {
        assert!(
            !locals.contains(rejected),
            "expected Kotlin local `{rejected}` NOT to be single-write, got {locals:?}"
        );
    }

    assert!(fields.contains("propOnce"));
    assert!(fields.contains("propInFinally"));
    assert!(!fields.contains("propTwice"));
    assert!(!fields.contains("propInLoop"));
    assert!(!fields.contains("propInBreakLoop"));
}

#[test]
fn single_write_recomputes_on_java_and_kotlin_edits() {
    let (mut java_db, java_sf) = TestDb::single_java(
        r#"
class C {
    void stable() { int keep = 1; }
    void edited() { int x = 1; }
}
"#,
    );
    {
        let edited = find_java_func(&java_db, java_sf, ".edited");
        let bwsm = function_body(java_db.db(), edited);
        let res = single_write_analysis(java_db.db(), edited);
        assert!(binding_names(&bwsm.body, &res.single_write_locals).contains("x"));
    }
    java_db.set_file_text(
        java_sf,
        r#"
class C {
    void stable() { int keep = 1; }
    void edited() { int x = 1; x = 2; }
}
"#,
    );
    {
        let edited = find_java_func(&java_db, java_sf, ".edited");
        let bwsm = function_body(java_db.db(), edited);
        let res = single_write_analysis(java_db.db(), edited);
        assert!(!binding_names(&bwsm.body, &res.single_write_locals).contains("x"));
        let stable = find_java_func(&java_db, java_sf, ".stable");
        let stable_bwsm = function_body(java_db.db(), stable);
        let stable_res = single_write_analysis(java_db.db(), stable);
        assert!(binding_names(&stable_bwsm.body, &stable_res.single_write_locals).contains("keep"));
    }

    let (mut kt_db, kt_sf) = TestDb::single_kotlin(
        r#"
fun stable() { var keep = 1 }
fun edited() { var x = 1 }
"#,
    );
    {
        let edited = find_kotlin_func(&kt_db, kt_sf, "edited");
        let bwsm = function_body(kt_db.db(), edited);
        let res = single_write_analysis(kt_db.db(), edited);
        assert!(binding_names(&bwsm.body, &res.single_write_locals).contains("x"));
    }
    kt_db.set_file_text(
        kt_sf,
        r#"
fun stable() { var keep = 1 }
fun edited() { var x = 1; x = 2 }
"#,
    );
    {
        let edited = find_kotlin_func(&kt_db, kt_sf, "edited");
        let bwsm = function_body(kt_db.db(), edited);
        let res = single_write_analysis(kt_db.db(), edited);
        assert!(!binding_names(&bwsm.body, &res.single_write_locals).contains("x"));
        let stable = find_kotlin_func(&kt_db, kt_sf, "stable");
        let stable_bwsm = function_body(kt_db.db(), stable);
        let stable_res = single_write_analysis(kt_db.db(), stable);
        assert!(binding_names(&stable_bwsm.body, &stable_res.single_write_locals).contains("keep"));
    }
}

#[test]
fn empty_block_and_inner_class_writes_preserve_multi_write_state() {
    let (db, sf) = TestDb::single_java(
        r#"
class C {
    int f;
    void emptyBranch(boolean cond) {
        int x = 0;
        if (cond) {
        }
        x = 1;
    }
    void innerClassWrite() {
        f = 1;
        Runnable r = new Runnable() {
            public void run() { f = 2; }
        };
        r.run();
    }
}
"#,
    );
    let empty_branch = find_java_func(&db, sf, ".emptyBranch");
    let bwsm = function_body(db.db(), empty_branch);
    let res = single_write_analysis(db.db(), empty_branch);
    assert!(
        !binding_names(&bwsm.body, &res.single_write_locals).contains("x"),
        "a vacuous block between two writes must not reset possibly_written"
    );

    let inner_write = find_java_func(&db, sf, ".innerClassWrite");
    let inner_res = single_write_analysis(db.db(), inner_write);
    assert!(
        !field_names(db.db(), sf, &inner_res.single_write_fields).contains("f"),
        "a field written again inside an anonymous class must not be single-write"
    );
}
