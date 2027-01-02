// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exhaustive contract tests for [`vlie_cfg_queries::not_effectively_final_locals`].

use std::collections::BTreeSet;
use std::sync::Arc;

use vlie_cfg_queries::not_effectively_final_locals;
use vlie_core::Language;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, FunctionLoc, file_functions, function_body};
use vlie_salsa::{SourceFile, TestDb};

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

fn nef_names(db: &TestDb, sf: SourceFile, suffix: &str) -> BTreeSet<String> {
    let func = find_java_func(db, sf, suffix);
    let bwsm = function_body(db.db(), func);
    let nef = not_effectively_final_locals(db.db(), func);
    nef.iter()
        .map(|b| bwsm.body.bindings[*b].name.as_str().to_owned())
        .collect()
}

fn bindings_named<'db>(body: &Body<'db>, name: &str) -> Vec<BindingId<'db>> {
    body.bindings
        .iter()
        .filter_map(|(id, b)| (b.name == name).then_some(id))
        .collect()
}

fn assert_nef_exact(src: &str, method: &str, expected: &[&str]) {
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let actual = nef_names(&db, sf, method);
    let want: BTreeSet<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(actual, want, "mismatch for {method}");
}

#[test]
fn java_finals_single_init_branches_and_direct_reassignment() {
    let src = r#"
class C {
    void m(boolean c) {
        final int finalInit = 1;
        final int finalBlankOnce;
        finalBlankOnce = 2;
        final int finalBranches;
        if (c) { finalBranches = 1; } else { finalBranches = 2; }
        final int finalReassigned = 1;
        finalReassigned = 2;
        final int finalBlankReassigned;
        if (c) { finalBlankReassigned = 1; }
        finalBlankReassigned = 2;

        int singleInit = 10;
        int blankBothBranches;
        if (c) { blankBothBranches = 1; } else { blankBothBranches = 2; }
        int blankOneBranch;
        if (c) { blankOneBranch = 1; }

        int reassigned = 1;
        reassigned = 2;
        int reassignedInBranch = 1;
        if (c) { reassignedInBranch = 2; }
        int blankThenReassigned;
        blankThenReassigned = 1;
        blankThenReassigned = 2;
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &[
            "blankThenReassigned",
            "finalBlankReassigned",
            "finalReassigned",
            "reassigned",
            "reassignedInBranch",
        ],
    );
}

#[test]
fn java_compound_assignments_and_increment_decrement_operators() {
    let src = r#"
class C {
    void m() {
        int add = 1; add += 2;
        int sub = 1; sub -= 2;
        int mul = 1; mul *= 2;
        int div = 4; div /= 2;
        int rem = 5; rem %= 2;
        int band = 3; band &= 1;
        int bor = 1; bor |= 2;
        int bxor = 3; bxor ^= 1;
        int shl = 1; shl <<= 1;
        int shr = 4; shr >>= 1;
        int ushr = 4; ushr >>>= 1;

        int preInc = 0; ++preInc;
        int postInc = 0; postInc++;
        int preDec = 0; --preDec;
        int postDec = 0; postDec--;

        int untouched = add + sub + mul + div + rem + band + bor + bxor
            + shl + shr + ushr + preInc + postInc + preDec + postDec;
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &[
            "add", "band", "bor", "bxor", "div", "mul", "postDec", "postInc", "preDec", "preInc",
            "rem", "shl", "shr", "sub", "ushr",
        ],
    );
}

#[test]
fn java_loops_while_for_do_while_and_enhanced_for() {
    let src = r#"
class C {
    void m(boolean c, int[] arr) {
        int inWhile = 0;
        while (c) {
            inWhile = 1;
            int freshInWhile = 2;
        }
        int blankInWhile;
        while (c) { blankInWhile = 1; }

        int inDoWhile;
        do {
            inDoWhile = 1;
            int freshInDo = 2;
        } while (c);
        int inDoWhileOnce;
        do { inDoWhileOnce = 1; } while (false);

        int inFor = 0;
        for (int idx = 0; idx < 3; idx++) {
            inFor = idx;
            int perIter = idx;
        }
        for (int cleanLoop = 0; cleanLoop < 1; ) { break; }

        for (int itemUntouched : arr) { int copy = itemUntouched; }
        for (int itemReassigned : arr) { itemReassigned = 99; }
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &[
            "blankInWhile",
            "idx",
            "inDoWhile",
            "inFor",
            "inWhile",
            "itemReassigned",
        ],
    );
}

#[test]
fn java_try_catch_finally_and_catch_parameters_and_try_with_resources() {
    let src = r#"
class C {
    interface Res extends AutoCloseable { void close(); }
    Res open() { return null; }
    void work() {}

    void m() {
        int onlyTry;
        int tryAndCatch;
        int onlyCatch;
        int onlyFinally;
        int tryAndFinally;
        int initThenCatch = 0;

        try {
            onlyTry = 1;
            tryAndCatch = 1;
            tryAndFinally = 1;
            work();
        } catch (IllegalArgumentException singleUntouched) {
            onlyCatch = 2;
            tryAndCatch = 2;
            initThenCatch = 2;
        } catch (IllegalStateException singleReassigned) {
            singleReassigned = new IllegalStateException();
        } catch (NullPointerException | ArithmeticException multiUntouched) {
            work();
        } catch (IndexOutOfBoundsException | ClassCastException multiReassigned) {
            multiReassigned = new RuntimeException();
        } finally {
            onlyFinally = 3;
            tryAndFinally = 3;
        }

        Res preUntouched = open();
        try (preUntouched) { work(); }

        Res preReassigned = open();
        preReassigned = open();
        try (preReassigned) { work(); }

        try (Res declUntouched = open(); Res declReassigned = open()) {
            declReassigned = open();
        }
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &[
            "declReassigned",
            "initThenCatch",
            "multiReassigned",
            "preReassigned",
            "singleReassigned",
            "tryAndCatch",
            "tryAndFinally",
        ],
    );
}

#[test]
fn java_switch_arms_fallthrough_and_case_scoped_reassignment() {
    let src = r#"
class C {
    void m(int k) {
        int initMutatedInArm = 0;
        int blankExclusive;
        int blankFallthrough;
        int blankRule;

        switch (k) {
            case 1:
                initMutatedInArm = 1;
                blankExclusive = 1;
                blankFallthrough = 1;
            case 2:
                blankFallthrough = 2;
                break;
            default:
                blankExclusive = 3;
                break;
        }
        switch (k) {
            case 1 -> blankRule = 10;
            default -> blankRule = 20;
        }
        // JLS 16.2.9: a local initialized in a case that does not fall into a
        // later case is definitely unassigned in the later case.
        switch (k) {
            case 1: int caseScoped = 1; break;
            case 2: caseScoped = 2; break;
        }
        switch (k) {
            case 1: int caseFall = 1;
            case 2: caseFall = 2; break;
        }
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &["blankFallthrough", "caseFall", "initMutatedInArm"],
    );
}

#[test]
fn java_parameters_lambdas_and_inner_classes() {
    let src = r#"
class C {
    interface Fn { int apply(int p); }
    interface R { void run(); }

    void m(
        int paramUntouched,
        int paramReassigned,
        int paramCompound,
        int paramInc,
        final int finalParamUntouched,
        final int finalParamReassigned
    ) {
        paramReassigned = 1;
        paramCompound += 2;
        paramInc++;
        finalParamReassigned = 3;

        int readInLambda = 10;
        int writtenInLambda = 20;
        int writtenInNestedLambda = 30;
        Fn lam = (int lamParamUntouched) -> {
            int lamLocalClean = lamParamUntouched + readInLambda;
            int lamLocalMut = 1; lamLocalMut = 2;
            writtenInLambda = 21;
            Fn nested = (int nestedParamMut) -> {
                nestedParamMut = 99;
                writtenInNestedLambda = 31;
                return nestedParamMut;
            };
            return lamLocalClean + lamLocalMut + nested.apply(0);
        };
        Fn lamMutParam = (int lamParamReassigned) -> {
            lamParamReassigned = 5;
            return lamParamReassigned;
        };

        int readInAnon = 40;
        int writtenInAnon = 50;
        int writtenInLocalClass = 60;
        int writtenInNestedClass = 70;
        R anon = new R() {
            public void run() {
                int tmp = readInAnon;
                writtenInAnon = tmp + 1;
                class NestedInAnon {
                    void mutate() { writtenInNestedClass++; }
                }
            }
        };
        class LocalHelper {
            void mutate() { writtenInLocalClass += 1; }
        }
    }
}
"#;
    assert_nef_exact(
        src,
        ".m",
        &[
            "finalParamReassigned",
            "lamLocalMut",
            "lamParamReassigned",
            "nestedParamMut",
            "paramCompound",
            "paramInc",
            "paramReassigned",
            "writtenInAnon",
            "writtenInLambda",
            "writtenInLocalClass",
            "writtenInNestedClass",
            "writtenInNestedLambda",
        ],
    );
}

#[test]
fn java_shadowed_locals_in_sibling_blocks_and_inner_classes_do_not_taint_outer_binding() {
    let src = r#"
class C {
    interface R { void run(); }
    void siblingBlocks() {
        { int x = 1; }
        { int x = 1; x = 2; }
    }
    void innerShadowing() {
        int outer = 1;
        int alsoOuter = 2;
        R anon = new R() {
            public void run() { int outer = 10; outer = 20; }
        };
        class Local {
            void f(int alsoOuter) { alsoOuter = 30; }
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();

    let sib = find_java_func(&db, sf, ".siblingBlocks");
    let sib_body = function_body(db.db(), sib);
    let x_bindings = bindings_named(&sib_body.body, "x");
    assert_eq!(x_bindings.len(), 2, "expected two distinct `x` bindings");
    let sib_nef = not_effectively_final_locals(db.db(), sib);
    assert!(!sib_nef.contains(&x_bindings[0]));
    assert!(sib_nef.contains(&x_bindings[1]));

    let inner = find_java_func(&db, sf, ".innerShadowing");
    assert!(not_effectively_final_locals(db.db(), inner).is_empty());
}

#[test]
fn java_dead_and_unreachable_code_follows_jls_possible_assignment_rules() {
    let src = r#"
class C {
    interface R { void run(); }
    void deadAfterReturn(int paramDeadWrite) {
        int singleDeadWrite = 1;
        int doubleDeadWrite = 1;
        return;
        singleDeadWrite = 2;
        doubleDeadWrite = 2;
        doubleDeadWrite = 3;
        paramDeadWrite = 4;
    }
    void deadInFalseBranches() {
        int vacuousSingle = 1;
        if (false) { vacuousSingle = 2; }

        int vacuousDouble = 1;
        if (false) { vacuousDouble = 2; vacuousDouble = 3; }

        int whileFalseSingle = 1;
        while (false) { whileFalseSingle = 2; }

        int lambdaWriteInFalseBranch = 1;
        if (false) { R r = () -> { lambdaWriteInFalseBranch = 2; }; }
    }
}
"#;
    // Dead blocks after `return` start from bottom (empty): a single dead local
    // write sees `possibly_assigned == false`, a second write in the same dead
    // block sees `true`, and parameter writes are always flagged.
    assert_nef_exact(
        src,
        ".deadAfterReturn",
        &["doubleDeadWrite", "paramDeadWrite"],
    );
    // Along `if (false)`, `CfgOp::Vacuous` empties `possibly_assigned` (JLS
    // 16.1.1); nested lambda writes to outer locals are flagged unconditionally.
    assert_nef_exact(
        src,
        ".deadInFalseBranches",
        &["lambdaWriteInFalseBranch", "vacuousDouble"],
    );
}

#[test]
fn bodyless_java_and_all_kotlin_bodies_return_empty() {
    let java_src = concat!(
        "interface I { void ifaceMethod(int x); }\n",
        "abstract class A { abstract void abstractMethod(int x); native void nativeMethod(int x); }\n",
    );
    let kt_src = concat!(
        "interface KI { fun ifaceMethod(x: Int) }\n",
        "fun ktMutating(a: Int): Int { var x = a; x = 2; x += 3; val fn = { x = 4 }; fn(); return x }\n",
    );
    let mut db = TestDb::new();
    let (java_sf, _) = db.add_java(java_src);
    let (kt_sf, _) = db.add_kotlin(kt_src);
    let (kts_sf, _) = db.add_file_at("script.kts", "var x = 1\nx = 2\n", Language::KotlinScript);
    db.seal_workspace();

    for name in [".ifaceMethod", ".abstractMethod", ".nativeMethod"] {
        assert!(
            not_effectively_final_locals(db.db(), find_java_func(&db, java_sf, name)).is_empty()
        );
    }
    assert!(
        not_effectively_final_locals(db.db(), find_kotlin_func(&db, kt_sf, "ktMutating"))
            .is_empty()
    );
    assert!(
        not_effectively_final_locals(db.db(), find_kotlin_func(&db, kt_sf, ".ifaceMethod"))
            .is_empty()
    );
    let kts_funcs = file_functions(db.db(), kts_sf);
    assert_eq!(kts_funcs.len(), 1);
    assert!(not_effectively_final_locals(db.db(), kts_funcs[0]).is_empty());
}

#[test]
fn incremental_edits_toggle_effective_finality_and_preserve_unchanged_sibling() {
    let v1 = "class C { void stable() { int stayMut = 1; stayMut = 2; int stayFinal = 3; } void target() { int x = 1; } }";
    let v2 = "class C { void stable() { int stayMut = 1; stayMut = 2; int stayFinal = 3; } void target() { int x = 1; x = 2; } }";
    let v3 = "class C { void stable() { int stayMut = 1; stayMut = 2; int stayFinal = 3; } void target() { int x = 1; int y = x + 1; } }";

    let (mut db, sf) = TestDb::single_java(v1);
    db.seal_workspace();

    {
        let target = find_java_func(&db, sf, ".target");
        let r1 = not_effectively_final_locals(db.db(), target);
        let r2 = not_effectively_final_locals(db.db(), target);
        assert!(Arc::ptr_eq(&r1, &r2));
        assert!(r1.is_empty());
        assert_eq!(
            nef_names(&db, sf, ".stable"),
            BTreeSet::from(["stayMut".to_owned()])
        );
    }

    db.set_file_text(sf, v2);
    assert_eq!(
        nef_names(&db, sf, ".target"),
        BTreeSet::from(["x".to_owned()])
    );
    assert_eq!(
        nef_names(&db, sf, ".stable"),
        BTreeSet::from(["stayMut".to_owned()])
    );

    db.set_file_text(sf, v3);
    assert!(nef_names(&db, sf, ".target").is_empty());
    assert_eq!(
        nef_names(&db, sf, ".stable"),
        BTreeSet::from(["stayMut".to_owned()])
    );
}
