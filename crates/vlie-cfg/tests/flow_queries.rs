// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for the shared Salsa flow queries: [`single_write_analysis`],
//! [`collection_mutation_analysis`], and [`nullability_flow`].

use rustc_hash::FxHashSet;
use vlie_cfg::{
    CollectionKind, FlowNullability, collection_mutation_analysis, nullability_flow,
    single_write_analysis,
};
use vlie_def::{ClassViewKey, type_decl_in};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir::{BindingId, Body, Expr, ExprId, FunctionLoc, function_body};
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
    fields: &FxHashSet<vlie_hir::MemberId<'db>>,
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

fn binding_by_name<'db>(body: &Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings
        .iter()
        .find(|(_, data)| data.name.as_str() == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("binding `{name}` not found"))
}

/// Find the argument expression of every call named `mark` (e.g. `mark(x)`),
/// in source order.
fn marked_arg_exprs<'db>(body: &Body<'db>, mark_name: &str) -> Vec<ExprId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(_, expr)| {
            let Expr::Call {
                method_name, args, ..
            } = expr
            else {
                return None;
            };
            (method_name.as_str() == mark_name).then(|| args.first().copied())?
        })
        .collect()
}

// ── Single-write analysis (Java) ───────────────────────────────────────────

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

// ── Single-write analysis (Kotlin) ─────────────────────────────────────────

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

    assert!(
        fields.contains("propOnce"),
        "expected `propOnce` single-write, got {fields:?}"
    );
    assert!(
        fields.contains("propInFinally"),
        "expected `propInFinally` single-write, got {fields:?}"
    );
    assert!(
        !fields.contains("propTwice"),
        "expected `propTwice` NOT single-write, got {fields:?}"
    );
    assert!(
        !fields.contains("propInLoop"),
        "expected `propInLoop` NOT single-write, got {fields:?}"
    );
}

// ── Collection-mutation analysis (Java) ────────────────────────────────────

const JAVA_COLLECTION_STUBS: &str = r#"
package java.util;
public interface Iterator<E> { boolean hasNext(); E next(); void remove(); }
public interface Collection<E> {
    int size();
    boolean isEmpty();
    boolean add(E e);
    boolean remove(Object o);
    void clear();
    Iterator<E> iterator();
}
public interface List<E> extends Collection<E> {
    E get(int index);
    E set(int index, E element);
    List<E> subList(int from, int to);
}
public class ArrayList<E> implements List<E> {
    public int size() { return 0; }
    public boolean isEmpty() { return true; }
    public boolean add(E e) { return true; }
    public boolean remove(Object o) { return false; }
    public void clear() {}
    public Iterator<E> iterator() { return null; }
    public E get(int index) { return null; }
    public E set(int index, E element) { return null; }
    public List<E> subList(int from, int to) { return this; }
}
public interface Set<E> extends Collection<E> {}
public class HashSet<E> implements Set<E> {
    public int size() { return 0; }
    public boolean isEmpty() { return true; }
    public boolean add(E e) { return true; }
    public boolean remove(Object o) { return false; }
    public void clear() {}
    public Iterator<E> iterator() { return null; }
}
public interface Map<K, V> {
    int size();
    V get(Object k);
    V put(K k, V v);
    void clear();
    Set<K> keySet();
}
public class HashMap<K, V> implements Map<K, V> {
    public int size() { return 0; }
    public V get(Object k) { return null; }
    public V put(K k, V v) { return null; }
    public void clear() {}
    public Set<K> keySet() { return null; }
}
"#;

#[test]
fn java_collection_mutation_reads_mutators_views_loops_finally_and_lambdas() {
    let mut db = TestDb::new();
    db.add_java(JAVA_COLLECTION_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;

class C {
    interface R { void run(); }
    void work() {}

    void check(boolean cond, List<String> readOnlyList, Set<String> readOnlySet, Map<String, String> readOnlyMap) {
        int a = readOnlyList.size();
        boolean b = readOnlySet.isEmpty();
        String c = readOnlyMap.get("k");

        ArrayList<String> mutatedList = new ArrayList<String>();
        mutatedList.add("x");

        HashSet<String> mutatedInLoop = new HashSet<String>();
        while (cond) {
            mutatedInLoop.remove("x");
        }

        HashMap<String, String> mutatedInFinally = new HashMap<String, String>();
        try {
            work();
        } finally {
            mutatedInFinally.put("a", "b");
        }

        ArrayList<String> mutatedInLambda = new ArrayList<String>();
        R r = () -> {
            mutatedInLambda.clear();
        };

        ArrayList<String> mutatedViaIterator = new ArrayList<String>();
        mutatedViaIterator.iterator().remove();

        HashMap<String, String> mutatedViaKeySet = new HashMap<String, String>();
        mutatedViaKeySet.keySet().clear();

        ArrayList<String> mutatedInAnon = new ArrayList<String>();
        R anon = new R() {
            public void run() {
                mutatedInAnon.add("z");
            }
        };
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "readOnlyList")),
        Some(&CollectionKind::List)
    );
    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "readOnlySet")),
        Some(&CollectionKind::Set)
    );
    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "readOnlyMap")),
        Some(&CollectionKind::Map)
    );
    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "mutatedList")),
        Some(&CollectionKind::List)
    );
    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "mutatedInLoop")),
        Some(&CollectionKind::Set)
    );
    assert_eq!(
        res.collection_locals
            .get(&binding_by_name(&bwsm.body, "mutatedInFinally")),
        Some(&CollectionKind::Map)
    );

    for ro in ["readOnlyList", "readOnlySet", "readOnlyMap"] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(
            res.is_read_only_candidate(b),
            "expected `{ro}` to be read-only candidate"
        );
        assert!(!res.is_mutated(b), "expected `{ro}` not mutated");
    }

    for mut_name in [
        "mutatedList",
        "mutatedInLoop",
        "mutatedInFinally",
        "mutatedInLambda",
        "mutatedViaIterator",
        "mutatedViaKeySet",
        "mutatedInAnon",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
        assert!(
            !res.is_read_only_candidate(b),
            "expected `{mut_name}` not read-only"
        );
    }
}

// ── Collection-mutation analysis (Kotlin) ──────────────────────────────────

#[test]
fn kotlin_collection_mutation_calls_safe_calls_indexing_operators_and_control_flow() {
    let src = r#"
fun work() {}

fun check(
    cond: Boolean,
    readOnlyList: MutableList<String>,
    readOnlySet: MutableSet<String>,
    readOnlyMap: MutableMap<String, Int>,
    mutatedByCall: MutableList<String>,
    mutatedBySafeCall: MutableList<String>?,
    mutatedByIndex: MutableMap<String, Int>,
    mutatedByPlusAssign: MutableList<String>,
    mutatedInLoop: MutableSet<String>,
    mutatedInFinally: MutableMap<String, Int>,
    mutatedInLambda: MutableList<String>,
) {
    val s1 = readOnlyList.size
    val s2 = readOnlySet.size
    val s3 = readOnlyMap.size

    mutatedByCall.add("a")
    mutatedBySafeCall?.add("b")
    mutatedByIndex["k"] = 1
    mutatedByPlusAssign += "c"

    while (cond) {
        mutatedInLoop.remove("x")
    }

    try {
        work()
    } finally {
        mutatedInFinally.clear()
    }

    val f = {
        mutatedInLambda.add("d")
    }
}
"#;
    let (db, sf) = TestDb::single_kotlin(src);
    let func = find_kotlin_func(&db, sf, "check");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for (name, expected_kind) in [
        ("readOnlyList", CollectionKind::List),
        ("readOnlySet", CollectionKind::Set),
        ("readOnlyMap", CollectionKind::Map),
        ("mutatedByCall", CollectionKind::List),
        ("mutatedBySafeCall", CollectionKind::List),
        ("mutatedByIndex", CollectionKind::Map),
        ("mutatedByPlusAssign", CollectionKind::List),
        ("mutatedInLoop", CollectionKind::Set),
        ("mutatedInFinally", CollectionKind::Map),
        ("mutatedInLambda", CollectionKind::List),
    ] {
        let b = binding_by_name(&bwsm.body, name);
        assert_eq!(
            res.collection_locals.get(&b),
            Some(&expected_kind),
            "wrong CollectionKind for `{name}`"
        );
    }

    for ro in ["readOnlyList", "readOnlySet", "readOnlyMap"] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(
            res.is_read_only_candidate(b),
            "expected `{ro}` to be read-only candidate"
        );
    }

    for mut_name in [
        "mutatedByCall",
        "mutatedBySafeCall",
        "mutatedByIndex",
        "mutatedByPlusAssign",
        "mutatedInLoop",
        "mutatedInFinally",
        "mutatedInLambda",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
    }
}

// ── Nullability flow (Java) ────────────────────────────────────────────────

#[test]
fn java_nullability_flow_branches_loops_try_finally_and_lambdas() {
    let src = r#"
class C {
    interface R { void run(); }
    void useNotNull(Object o) {}
    void useAlwaysNull(Object o) {}
    void useMayBeNull(Object o) {}
    void work() {}
    String next() { return null; }

    void check(boolean cond, String param, Object obj) {
        String nonNull = "hello";
        useNotNull(nonNull);

        String alwaysNull = null;
        useAlwaysNull(alwaysNull);

        useMayBeNull(param);

        if (param != null) {
            useNotNull(param);
        } else {
            useAlwaysNull(param);
        }

        if (obj instanceof String) {
            useNotNull(obj);
        }

        String loopNull = "start";
        while (cond) {
            useMayBeNull(loopNull);
            loopNull = null;
        }

        String guardedLoop = param;
        while (guardedLoop != null) {
            useNotNull(guardedLoop);
            guardedLoop = next();
        }
        useAlwaysNull(guardedLoop);

        String tryAssigned = null;
        try {
            tryAssigned = "ok";
        } finally {
            useMayBeNull(tryAssigned);
        }

        String tryAlwaysNonNull = "ok";
        try {
            work();
        } finally {
            useNotNull(tryAlwaysNonNull);
        }

        if (param != null) {
            R r = () -> {
                useNotNull(param);
            };
        }

        String mutatedCapture = "ok";
        R r2 = () -> {
            useMayBeNull(mutatedCapture);
        };
        mutatedCapture = null;
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 6, "expected 6 useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "Java useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 3, "expected 3 useAlwaysNull sites");
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "Java useAlwaysNull[{idx}] should be AlwaysNull"
        );
        assert!(res.can_be_null_at(arg));
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 4, "expected 4 useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "Java useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
    }
}

// ── Nullability flow (Kotlin) ──────────────────────────────────────────────

#[test]
fn kotlin_nullability_flow_narrowings_loops_try_finally_and_lambdas() {
    let src = r#"
fun useNotNull(x: Any?) {}
fun useAlwaysNull(x: Any?) {}
fun useMayBeNull(x: Any?) {}
fun work() {}
fun next(): String? = null

fun check(cond: Boolean, nonNullParam: String, nullableParam: String?, anyParam: Any?) {
    useNotNull(nonNullParam)
    useMayBeNull(nullableParam)

    if (nullableParam != null) {
        useNotNull(nullableParam)
    } else {
        useAlwaysNull(nullableParam)
    }

    if (anyParam is String) {
        useNotNull(anyParam)
    }

    var asserted: String? = nullableParam
    asserted!!
    useNotNull(asserted)

    var loopVal: String? = "init"
    while (cond) {
        useMayBeNull(loopVal)
        loopVal = null
    }

    var tryVal: String? = null
    try {
        tryVal = "ok"
    } finally {
        useMayBeNull(tryVal)
    }

    val tryNonNull = "ok"
    try {
        work()
    } finally {
        useNotNull(tryNonNull)
    }

    if (nullableParam != null) {
        val f = {
            useNotNull(nullableParam)
        }
    }

    var mutableCapture: String? = "ok"
    val f2 = {
        useMayBeNull(mutableCapture)
    }
    mutableCapture = null
}
"#;
    let (db, sf) = TestDb::single_kotlin(src);
    let func = find_kotlin_func(&db, sf, "check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 6, "expected 6 Kotlin useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "Kotlin useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 1, "expected 1 Kotlin useAlwaysNull site");
    assert_eq!(res.at_use(null_args[0]), Some(FlowNullability::AlwaysNull));
    assert!(res.can_be_null_at(null_args[0]));

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 4, "expected 4 Kotlin useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "Kotlin useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
    }
}

// ── Incremental Salsa recomputation ────────────────────────────────────────

#[test]
fn flow_queries_recompute_after_salsa_source_edit() {
    let mut db = TestDb::new();
    db.add_java(JAVA_COLLECTION_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;
class C {
    void use(Object o) {}
    void f(List<String> xs) {
        int x = 1;
        String s = "ok";
        use(s);
    }
}
"#,
    );
    db.seal_workspace();

    {
        let func = find_java_func(&db, sf, ".f");
        let bwsm = function_body(db.db(), func);
        let sw = single_write_analysis(db.db(), func);
        let cm = collection_mutation_analysis(db.db(), func);
        let nf = nullability_flow(db.db(), func);

        assert!(binding_names(&bwsm.body, &sw.single_write_locals).contains("x"));
        assert!(cm.is_read_only_candidate(binding_by_name(&bwsm.body, "xs")));
        let use_arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(nf.at_use(use_arg), Some(FlowNullability::NotNull));
    }

    db.set_file_text(
        sf,
        r#"
import java.util.*;
class C {
    void use(Object o) {}
    void f(List<String> xs) {
        int x = 1;
        x = 2;
        xs.add("a");
        String s = null;
        use(s);
    }
}
"#,
    );

    {
        let func = find_java_func(&db, sf, ".f");
        let bwsm = function_body(db.db(), func);
        let sw = single_write_analysis(db.db(), func);
        let cm = collection_mutation_analysis(db.db(), func);
        let nf = nullability_flow(db.db(), func);

        assert!(!binding_names(&bwsm.body, &sw.single_write_locals).contains("x"));
        assert!(cm.is_mutated(binding_by_name(&bwsm.body, "xs")));
        let use_arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(nf.at_use(use_arg), Some(FlowNullability::AlwaysNull));
    }
}
