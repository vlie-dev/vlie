// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case tests for [`single_write_analysis`] and [`SingleWriteResult`]
//! across Java, Kotlin, and KotlinScript.

use rustc_hash::FxHashSet;
use vlie_cfg_queries::{SingleWriteResult, single_write_analysis};
use vlie_core::Language;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, FunctionLoc, MemberId, function_body};
use vlie_salsa::{Db, SourceFile, TestDb};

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
fn java_branch_splits_switch_early_exits_and_never_written_locals() {
    let default_res: SingleWriteResult<'_> = SingleWriteResult::default();
    assert!(default_res.single_write_locals.is_empty());
    assert!(default_res.single_write_fields.is_empty());

    let src = r"
class C {
    void check(boolean c1, boolean c2, int k) {
        int splitOnce;
        if (c1) { splitOnce = 1; } else { splitOnce = 2; }

        int splitThenExtra;
        if (c1) { splitThenExtra = 1; } else { splitThenExtra = 2; }
        splitThenExtra = 3;

        int threeWayOnce;
        if (c1) { threeWayOnce = 1; }
        else if (c2) { threeWayOnce = 2; }
        else { threeWayOnce = 3; }

        int earlyThrowElse;
        if (c1) { earlyThrowElse = 1; } else { throw new RuntimeException(); }

        int earlyReturnElse;
        if (c1) { earlyReturnElse = 1; } else { return; }

        int declaredAfterReturn = 42;

        int switchAll;
        switch (k) {
            case 1: switchAll = 10; break;
            case 2: switchAll = 20; break;
            default: switchAll = 30; break;
        }

        int switchFallthrough;
        switch (k) {
            case 1: switchFallthrough = 1;
            case 2: switchFallthrough = 2; break;
            default: switchFallthrough = 3; break;
        }

        int switchMissing;
        switch (k) {
            case 1: switchMissing = 1; break;
            default: break;
        }

        int neverWritten;
    }
}
";
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let names = binding_names(&bwsm.body, &res.single_write_locals);

    for expected in [
        "c1",
        "c2",
        "k",
        "splitOnce",
        "threeWayOnce",
        "earlyThrowElse",
        "declaredAfterReturn",
        "switchAll",
    ] {
        assert!(
            names.contains(expected),
            "expected `{expected}` to be single-write, got {names:?}"
        );
    }

    for rejected in [
        "splitThenExtra",
        "earlyReturnElse",
        "switchFallthrough",
        "switchMissing",
        "neverWritten",
    ] {
        assert!(
            !names.contains(rejected),
            "expected `{rejected}` NOT to be single-write, got {names:?}"
        );
    }
}

#[test]
fn java_loops_compound_inc_dec_and_lambda_parameters() {
    let src = r#"
class C {
    interface Fn { void apply(int p); }

    void check(boolean cond, int pPlusEq, int pPreInc, int pPostDec, String[] items) {
        pPlusEq += 1;
        ++pPreInc;
        pPostDec--;

        int compoundLocal = 1; compoundLocal += 5;
        int preIncLocal = 1; ++preIncLocal;
        int postIncLocal = 1; postIncLocal++;
        int preDecLocal = 1; --preDecLocal;
        int postDecLocal = 1; postDecLocal--;

        int doWhileOuter;
        do { doWhileOuter = 1; } while (cond);

        int doWhileFalseLocal;
        do { doWhileFalseLocal = 1; } while (false);

        int breakLoopLocal;
        while (true) { breakLoopLocal = 1; break; }

        int forOuter = 0;
        for (int idx = 0; idx < 3; idx++) { forOuter = idx; }

        for (String enhancedReadOnly : items) { String copy = enhancedReadOnly; }
        for (String enhancedReassigned : items) { enhancedReassigned = "other"; }

        Fn keepParam = (int untouchedLambdaParam) -> { int inside = untouchedLambdaParam; };
        Fn mutParam = (int reassignedLambdaParam) -> { reassignedLambdaParam = 99; };
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let names = binding_names(&bwsm.body, &res.single_write_locals);

    for expected in [
        "cond",
        "items",
        "doWhileFalseLocal",
        "breakLoopLocal",
        "enhancedReadOnly",
        "copy",
        "keepParam",
        "untouchedLambdaParam",
        "inside",
        "mutParam",
    ] {
        assert!(
            names.contains(expected),
            "expected `{expected}` to be single-write, got {names:?}"
        );
    }

    for rejected in [
        "pPlusEq",
        "pPreInc",
        "pPostDec",
        "compoundLocal",
        "preIncLocal",
        "postIncLocal",
        "preDecLocal",
        "postDecLocal",
        "doWhileOuter",
        "forOuter",
        "idx",
        "enhancedReassigned",
        "reassignedLambdaParam",
    ] {
        assert!(
            !names.contains(rejected),
            "expected `{rejected}` NOT to be single-write, got {names:?}"
        );
    }
}

#[test]
fn java_try_catch_unreachable_vacuous_and_local_classes() {
    let src = r"
class C {
    int localClassField;
    int cleanField;
    void work() {}

    void check(boolean cond) {
        this.localClassField = 1;
        this.cleanField = 1;

        int tryThenCatchThrows;
        try { work(); tryThenCatchThrows = 1; }
        catch (RuntimeException e1) { throw e1; }

        int tryThrowsCatchAssigns;
        try { throw new RuntimeException(); }
        catch (RuntimeException e2) { tryThrowsCatchAssigns = 1; }

        int catchAndFinally;
        try { work(); }
        catch (RuntimeException e3) { catchAndFinally = 1; }
        finally { catchAndFinally = 2; }

        int vacuousSecond = 1;
        if (false) { vacuousSecond = 2; }

        int vacuousOnlyElse;
        if (true) { vacuousOnlyElse = 1; }

        int localClassRead = 10;
        int localClassMutated = 20;
        class LocalHelper {
            void go() {
                int r = localClassRead;
                localClassMutated = 30;
                localClassField = 2;
            }
        }

        int unreachableSecond = 1;
        if (cond) { return; unreachableSecond = 2; }
    }

    void alwaysThrows() {
        int x = 1;
        this.cleanField = 1;
        throw new RuntimeException();
    }

    void infiniteLoop() {
        int x = 1;
        while (true) {}
    }
}
";
    let (db, sf) = TestDb::single_java(src);

    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let names = binding_names(&bwsm.body, &res.single_write_locals);
    let fields = field_names(db.db(), sf, &res.single_write_fields);

    for expected in [
        "cond",
        "tryThenCatchThrows",
        "tryThrowsCatchAssigns",
        "unreachableSecond",
        "vacuousOnlyElse",
        "localClassRead",
    ] {
        assert!(
            names.contains(expected),
            "expected `{expected}` to be single-write, got {names:?}"
        );
    }

    for rejected in ["catchAndFinally", "vacuousSecond", "localClassMutated"] {
        assert!(
            !names.contains(rejected),
            "expected `{rejected}` NOT to be single-write, got {names:?}"
        );
    }
    assert!(fields.contains("cleanField"));
    assert!(
        !fields.contains("localClassField"),
        "field written in local class must not be single-write"
    );

    for no_exit in [".alwaysThrows", ".infiniteLoop"] {
        let f = find_java_func(&db, sf, no_exit);
        let r = single_write_analysis(db.db(), f);
        assert!(r.single_write_locals.is_empty(), "{no_exit} locals");
        assert!(r.single_write_fields.is_empty(), "{no_exit} fields");
    }
}

#[test]
fn java_fields_compound_inc_dec_vacuous_try_catch_and_dead_writes() {
    let src = r"
class C {
    int fPlusEq; int fPreInc; int fPreDec; int fPostDec;
    int fTryAndCatch; int fTryCatchThrows;
    int fVacuousTwice; int fVacuousOnce;
    int fDeadSecond; int fForLoop;
    void work() {}

    C(boolean cond) {
        this.fPlusEq += 1;
        ++this.fPreInc;
        --this.fPreDec;
        this.fPostDec--;

        try { this.fTryAndCatch = 1; }
        catch (RuntimeException e) { this.fTryAndCatch = 2; }

        try { work(); this.fTryCatchThrows = 1; }
        catch (RuntimeException e) { throw e; }

        this.fVacuousTwice = 1;
        if (false) { this.fVacuousTwice = 2; }

        if (true) { this.fVacuousOnce = 1; }

        this.fDeadSecond = 1;
        if (cond) { return; this.fDeadSecond = 2; }

        for (int i = 0; i < 2; i++) { this.fForLoop = i; }
    }
}
";
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".C");
    let res = single_write_analysis(db.db(), func);
    let fields = field_names(db.db(), sf, &res.single_write_fields);

    for expected in ["fTryCatchThrows", "fVacuousOnce", "fDeadSecond"] {
        assert!(
            fields.contains(expected),
            "expected field `{expected}` to be single-write, got {fields:?}"
        );
    }

    for rejected in [
        "fPlusEq",
        "fPreInc",
        "fPreDec",
        "fPostDec",
        "fTryAndCatch",
        "fVacuousTwice",
        "fForLoop",
    ] {
        assert!(
            !fields.contains(rejected),
            "expected field `{rejected}` NOT to be single-write, got {fields:?}"
        );
    }
}

#[test]
fn kotlin_vars_lateinit_destructuring_when_operators_and_inner_objects() {
    let src = r#"
class Box { operator fun plusAssign(x: Int) {} }
class Iter { operator fun hasNext(): Boolean = false; operator fun next(): String = "" }
class Items { operator fun iterator(): Iter = Iter() }
data class Pair2(val a: Int, val b: Int)

class K {
    lateinit var lateOnce: String
    lateinit var lateTwice: String
    lateinit var lateBoth: String
    lateinit var lateOneBranch: String
    lateinit var lateNever: String
    var propPlusEq: Int = 0
    var propInc: Int = 0
    var propBox: Box = Box()
    var propWrittenInObj: Int = 0
    var propWrittenInLocalClass: Int = 0
    fun work() {}

    fun check(cond: Boolean, tag: Int, p: Pair2, items: Items) {
        var neverWritten: Int
        var writtenOnce = 10
        var writtenTwice = 10; writtenTwice = 20

        var compoundVar = 1; compoundVar += 2
        var incVar = 1; incVar++
        var decVar = 1; --decVar

        val (destructA, destructB) = p

        var whenAll: Int
        when (tag) { 1 -> whenAll = 1; 2 -> whenAll = 2; else -> whenAll = 3 }

        var whenMissing: Int
        when (tag) { 1 -> whenMissing = 1; else -> {} }

        var whenThenExtra: Int
        when (tag) { 1 -> whenThenExtra = 1; else -> whenThenExtra = 2 }
        whenThenExtra = 3

        var doWhileOuter: Int
        do { doWhileOuter = 1 } while (cond)

        for (item in items) { val copy = item }

        var tryCatchThrows: Int
        try { work(); tryCatchThrows = 1 } catch (e: RuntimeException) { throw e }

        var tryAndCatch: Int
        try { tryAndCatch = 1 } catch (e: RuntimeException) { tryAndCatch = 2 }

        lateOnce = "ok"
        lateTwice = "a"; lateTwice = "b"
        if (cond) { lateBoth = "a" } else { lateBoth = "b" }
        if (cond) { lateOneBranch = "only" }

        propPlusEq += 1
        propInc++

        // `plusAssign` is an assignment operator and does not reassign `propBox`.
        propBox = Box()
        propBox += 1

        propWrittenInObj = 1
        val obj = object {
            fun mutate() { propWrittenInObj = 2; propBox += 2 }
        }
        obj.mutate()

        propWrittenInLocalClass = 1
        class LocalMut { fun mutate() { propWrittenInLocalClass = 2 } }

        // Place early return after all single-write properties are initialized.
        var unreachableSecond = 1
        if (cond) { return; unreachableSecond = 2 }
    }

    fun alwaysThrows(): Nothing {
        var x = 1
        lateOnce = "unreachableExit"
        throw RuntimeException()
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
        "tag",
        "p",
        "items",
        "writtenOnce",
        "destructA",
        "destructB",
        "whenAll",
        "item",
        "copy",
        "tryCatchThrows",
        "unreachableSecond",
        "obj",
    ] {
        assert!(
            locals.contains(expected),
            "expected Kotlin local `{expected}` to be single-write, got {locals:?}"
        );
    }

    for rejected in [
        "neverWritten",
        "writtenTwice",
        "compoundVar",
        "incVar",
        "decVar",
        "whenMissing",
        "whenThenExtra",
        "doWhileOuter",
        "tryAndCatch",
    ] {
        assert!(
            !locals.contains(rejected),
            "expected Kotlin local `{rejected}` NOT to be single-write, got {locals:?}"
        );
    }

    for expected_field in ["lateOnce", "lateBoth", "propBox"] {
        assert!(
            fields.contains(expected_field),
            "expected property `{expected_field}` to be single-write, got {fields:?}"
        );
    }

    for rejected_field in [
        "lateTwice",
        "lateOneBranch",
        "lateNever",
        "propPlusEq",
        "propInc",
        "propWrittenInObj",
        "propWrittenInLocalClass",
    ] {
        assert!(
            !fields.contains(rejected_field),
            "expected property `{rejected_field}` NOT to be single-write, got {fields:?}"
        );
    }

    let boom = find_kotlin_func(&db, sf, ".alwaysThrows");
    let boom_res = single_write_analysis(db.db(), boom);
    assert!(boom_res.single_write_locals.is_empty());
    assert!(boom_res.single_write_fields.is_empty());
}

#[test]
fn incremental_edits_toggle_field_writes_and_kotlin_script_support() {
    let java_once = "class C { int f; void m() { int x = 1; this.f = 1; } }";
    let java_twice = "class C { int f; void m() { int x = 1; x = 2; this.f = 1; this.f = 2; } }";
    let (mut java_db, java_sf) = TestDb::single_java(java_once);

    let check_java = |db: &TestDb| {
        let func = find_java_func(db, java_sf, ".m");
        let bwsm = function_body(db.db(), func);
        let res = single_write_analysis(db.db(), func);
        (
            binding_names(&bwsm.body, &res.single_write_locals).contains("x"),
            field_names(db.db(), java_sf, &res.single_write_fields).contains("f"),
        )
    };
    assert_eq!(check_java(&java_db), (true, true));
    java_db.set_file_text(java_sf, java_twice);
    assert_eq!(check_java(&java_db), (false, false));
    java_db.set_file_text(java_sf, java_once);
    assert_eq!(check_java(&java_db), (true, true));

    let kt_once = "fun scriptFn() { var x = 1 }";
    let kt_twice = "fun scriptFn() { var x = 1; x = 2 }";
    let mut kt_db = TestDb::new();
    let (kt_sf, _) = kt_db.add_file_lang(kt_once, Language::KotlinScript);
    kt_db.seal_workspace();

    let check_kt = |db: &TestDb| {
        let func = find_kotlin_func(db, kt_sf, "scriptFn");
        let bwsm = function_body(db.db(), func);
        let res = single_write_analysis(db.db(), func);
        binding_names(&bwsm.body, &res.single_write_locals).contains("x")
    };
    assert!(check_kt(&kt_db));
    kt_db.set_file_text(kt_sf, kt_twice);
    assert!(!check_kt(&kt_db));
    kt_db.set_file_text(kt_sf, kt_once);
    assert!(check_kt(&kt_db));
}

#[test]
fn kotlin_local_written_inside_anonymous_object_or_local_class_is_disqualified() {
    let src = r#"
fun captureWrites() {
    var writtenInObj = 1
    var writtenInLocal = 1
    var readOnlyInObj = 1
    val obj = object {
        fun mutate() {
            writtenInObj = 2
            val copy = readOnlyInObj
        }
    }
    class Inner {
        fun mutate() {
            writtenInLocal = 2
        }
    }
    obj.mutate()
    Inner().mutate()
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let func = find_kotlin_func(&db, sf, "captureWrites");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let locals = binding_names(&bwsm.body, &res.single_write_locals);
    assert!(
        !locals.contains("writtenInObj"),
        "object write must disqualify: {locals:?}"
    );
    assert!(
        !locals.contains("writtenInLocal"),
        "local class write must disqualify: {locals:?}"
    );
    assert!(
        locals.contains("readOnlyInObj"),
        "read-only capture stays single-write: {locals:?}"
    );
}

#[test]
fn kotlin_compound_assign_in_anonymous_object_or_local_class_distinguishes_plus_assign_from_rebind()
{
    let src = r#"
class MyList {
    operator fun plusAssign(x: Int) {}
}

fun captureCompoundAssign() {
    val listInObj = MyList()
    val listInLocal = MyList()
    var counterInObj = 1
    var counterInLocal = 1
    val obj = object {
        fun mutate() {
            listInObj += 1
            counterInObj += 1
        }
    }
    class Inner {
        fun mutate() {
            listInLocal += 1
            counterInLocal += 1
        }
    }
    obj.mutate()
    Inner().mutate()
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let func = find_kotlin_func(&db, sf, "captureCompoundAssign");
    let bwsm = function_body(db.db(), func);
    let res = single_write_analysis(db.db(), func);
    let locals = binding_names(&bwsm.body, &res.single_write_locals);

    assert!(
        locals.contains("listInObj"),
        "plusAssign in anonymous object must not disqualify `listInObj`: {locals:?}"
    );
    assert!(
        locals.contains("listInLocal"),
        "plusAssign in local class must not disqualify `listInLocal`: {locals:?}"
    );
    assert!(
        !locals.contains("counterInObj"),
        "rebinding `+=` in anonymous object must disqualify `counterInObj`: {locals:?}"
    );
    assert!(
        !locals.contains("counterInLocal"),
        "rebinding `+=` in local class must disqualify `counterInLocal`: {locals:?}"
    );
}
