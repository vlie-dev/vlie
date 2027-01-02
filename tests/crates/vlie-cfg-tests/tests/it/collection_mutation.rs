// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`collection_mutation_analysis`] across Java and Kotlin bodies.

use vlie_cfg_queries::{CollectionKind, collection_mutation_analysis};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, FunctionLoc, function_body};
use vlie_salsa::SourceFile;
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

fn binding_by_name<'db>(body: &Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings
        .iter()
        .find(|(_, data)| data.name.as_str() == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("binding `{name}` not found"))
}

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
fn bodyless_declarations_return_empty_collection_mutation_results() {
    let (java_db, java_sf) = TestDb::single_java("abstract class A { abstract void m(); }");
    let java_res =
        collection_mutation_analysis(java_db.db(), find_java_func(&java_db, java_sf, ".m"));
    assert!(java_res.collection_locals.is_empty());
    assert!(java_res.mutated_locals.is_empty());

    let (kt_db, kt_sf) = TestDb::single_kotlin("interface I { fun m(xs: MutableList<String>) }");
    let kt_res = collection_mutation_analysis(kt_db.db(), find_kotlin_func(&kt_db, kt_sf, ".m"));
    assert!(kt_res.collection_locals.is_empty());
    assert!(kt_res.mutated_locals.is_empty());
}

#[test]
fn java_collection_mutation_reads_mutators_views_loops_finally_and_lambdas() {
    let mut db = TestDb::new();
    db.add_java(JAVA_COLLECTION_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;

class CustomList extends ArrayList<String> {
    public int add(int a, int b, int c) { return a + b + c; }
}

class C {
    interface R { void run(); }
    void work() {}

    void check(
        boolean cond,
        List<String> readOnlyList,
        Set<String> readOnlySet,
        Map<String, String> readOnlyMap
    ) {
        int a = readOnlyList.size();
        boolean b = readOnlySet.isEmpty();
        String c = readOnlyMap.get("k");

        CustomList unrelatedOverload = new CustomList();
        int sum = unrelatedOverload.add(1, 2, 3);

        ArrayList<String> unresolvedCall = new ArrayList<String>();
        unresolvedCall.doesNotExist("x");

        ArrayList<String> mutatedList = new ArrayList<String>();
        mutatedList.add("x");

        HashSet<String> mutatedInBranch = new HashSet<String>();
        if (cond) {
            mutatedInBranch.add("y");
        }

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

        ArrayList<String> deadInAnon = new ArrayList<String>();
        R deadAnon = new R() {
            public void run() {
                return;
                deadInAnon.add("unreachable");
            }
        };

        ArrayList<String> deadAfterReturn = new ArrayList<String>();
        return;
        deadAfterReturn.add("unreachable");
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
            .get(&binding_by_name(&bwsm.body, "unrelatedOverload")),
        Some(&CollectionKind::List)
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

    for ro in [
        "readOnlyList",
        "readOnlySet",
        "readOnlyMap",
        "unrelatedOverload",
        "unresolvedCall",
        "deadInAnon",
        "deadAfterReturn",
    ] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(
            res.is_read_only_candidate(b),
            "expected `{ro}` to be read-only candidate"
        );
        assert!(!res.is_mutated(b), "expected `{ro}` not mutated");
    }

    for mut_name in [
        "mutatedList",
        "mutatedInBranch",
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

#[test]
fn kotlin_collection_mutation_operators_subtypes_branches_and_dead_paths() {
    let mut db = TestDb::new();
    db.add_kotlin(
        r#"
package kotlin.collections

interface Collection<out E> { val size: Int }
interface MutableCollection<E> : Collection<E> {
    fun add(element: E): Boolean
    fun remove(element: E): Boolean
    fun clear()
}
interface List<out E> : Collection<E> { operator fun get(index: Int): E }
interface MutableList<E> : List<E>, MutableCollection<E> {
    operator fun set(index: Int, element: E): E
}
interface Set<out E> : Collection<E>
interface MutableSet<E> : Set<E>, MutableCollection<E>
interface Map<K, out V> { val size: Int; operator fun get(key: K): V? }
interface MutableMap<K, V> : Map<K, V> {
    fun put(key: K, value: V): V?
    operator fun set(key: K, value: V)
    fun clear()
}

operator fun <T> MutableList<T>.plusAssign(element: T) {}
operator fun <T> List<T>.plus(element: T): List<T> = this
"#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
import kotlin.collections.*

interface CustomReadOnlyList<E> : List<E>

fun work() {}

fun check(
    cond: Boolean,
    readOnlyList: List<String>,
    readOnlySet: Set<String>,
    readOnlyMap: Map<String, Int>,
    readOnlySubtype: CustomReadOnlyList<String>,
    unusedMutableList: MutableList<String>,
    unusedMutableSet: MutableSet<String>,
    unusedMutableMap: MutableMap<String, Int>,
    reboundByPlus: List<String>,
    mutatedByCall: MutableList<String>,
    mutatedBySafeCall: MutableList<String>?,
    mutatedByIndex: MutableMap<String, Int>,
    mutatedByPlusAssign: MutableList<String>,
    mutatedInBranch: MutableSet<String>,
    mutatedInLoop: MutableSet<String>,
    mutatedInFinally: MutableMap<String, Int>,
    mutatedInLambda: MutableList<String>,
    deadOnlyMutated: MutableList<String>,
) {
    val s1 = readOnlyList.size
    val s2 = readOnlySet.size
    val s3 = readOnlyMap.size
    val s4 = readOnlySubtype.size
    val s5 = unusedMutableList.size
    val s6 = unusedMutableSet.size
    val s7 = unusedMutableMap.size

    var rebound = reboundByPlus
    rebound += "x"

    mutatedByCall.add("a")
    mutatedBySafeCall?.add("b")
    mutatedByIndex["k"] = 1
    mutatedByPlusAssign += "c"

    if (cond) {
        mutatedInBranch.add("y")
    }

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

    return
    deadOnlyMutated.add("unreachable")
}
"#,
    );
    db.seal_workspace();

    let func = find_kotlin_func(&db, sf, "check");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for (name, expected_kind) in [
        ("readOnlyList", CollectionKind::List),
        ("readOnlySet", CollectionKind::Set),
        ("readOnlyMap", CollectionKind::Map),
        ("readOnlySubtype", CollectionKind::List),
        ("unusedMutableList", CollectionKind::List),
        ("unusedMutableSet", CollectionKind::Set),
        ("unusedMutableMap", CollectionKind::Map),
        ("rebound", CollectionKind::List),
        ("mutatedByCall", CollectionKind::List),
        ("mutatedBySafeCall", CollectionKind::List),
        ("mutatedByIndex", CollectionKind::Map),
        ("mutatedByPlusAssign", CollectionKind::List),
        ("mutatedInBranch", CollectionKind::Set),
        ("mutatedInLoop", CollectionKind::Set),
        ("mutatedInFinally", CollectionKind::Map),
        ("mutatedInLambda", CollectionKind::List),
        ("deadOnlyMutated", CollectionKind::List),
    ] {
        let b = binding_by_name(&bwsm.body, name);
        assert_eq!(
            res.collection_locals.get(&b),
            Some(&expected_kind),
            "wrong CollectionKind for `{name}`"
        );
    }

    for ro in [
        "readOnlyList",
        "readOnlySet",
        "readOnlyMap",
        "readOnlySubtype",
        "unusedMutableList",
        "unusedMutableSet",
        "unusedMutableMap",
        "rebound",
        "deadOnlyMutated",
    ] {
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
        "mutatedInBranch",
        "mutatedInLoop",
        "mutatedInFinally",
        "mutatedInLambda",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
        assert!(
            !res.is_read_only_candidate(b),
            "expected `{mut_name}` not read-only"
        );
    }
}

#[test]
fn collection_mutation_recomputes_on_java_and_kotlin_edits() {
    let mut java_db = TestDb::new();
    java_db.add_java(JAVA_COLLECTION_STUBS);
    let (java_sf, _) = java_db.add_java(
        r#"
import java.util.*;
class C {
    void f(List<String> xs) { xs.size(); }
}
"#,
    );
    java_db.seal_workspace();
    {
        let func = find_java_func(&java_db, java_sf, ".f");
        let bwsm = function_body(java_db.db(), func);
        let res = collection_mutation_analysis(java_db.db(), func);
        assert!(res.is_read_only_candidate(binding_by_name(&bwsm.body, "xs")));
    }
    java_db.set_file_text(
        java_sf,
        r#"
import java.util.*;
class C {
    void f(List<String> xs) { xs.add("a"); }
}
"#,
    );
    {
        let func = find_java_func(&java_db, java_sf, ".f");
        let bwsm = function_body(java_db.db(), func);
        let res = collection_mutation_analysis(java_db.db(), func);
        assert!(res.is_mutated(binding_by_name(&bwsm.body, "xs")));
    }

    let mut kt_db = TestDb::new();
    kt_db.add_kotlin(
        r#"
package kotlin.collections
operator fun <T> MutableList<T>.plusAssign(element: T) {}
"#,
    );
    let (kt_sf, _) = kt_db.add_kotlin(
        r#"
import kotlin.collections.*
fun f(xs: MutableList<String>) { val n = xs.size }
"#,
    );
    kt_db.seal_workspace();
    {
        let func = find_kotlin_func(&kt_db, kt_sf, "f");
        let bwsm = function_body(kt_db.db(), func);
        let res = collection_mutation_analysis(kt_db.db(), func);
        assert!(res.is_read_only_candidate(binding_by_name(&bwsm.body, "xs")));
    }
    kt_db.set_file_text(
        kt_sf,
        r#"
import kotlin.collections.*
fun f(xs: MutableList<String>) { xs += "a" }
"#,
    );
    {
        let func = find_kotlin_func(&kt_db, kt_sf, "f");
        let bwsm = function_body(kt_db.db(), func);
        let res = collection_mutation_analysis(kt_db.db(), func);
        assert!(res.is_mutated(binding_by_name(&bwsm.body, "xs")));
    }
}

#[test]
fn kotlin_safe_call_view_and_object_member_mutations() {
    let mut db = TestDb::new();
    db.add_kotlin(
        r#"
package kotlin.collections
interface List<out E> {
    val size: Int
}
interface MutableList<E> : List<E> {
    fun add(element: E): Boolean
    fun subList(fromIndex: Int, toIndex: Int): MutableList<E>
    fun asReversed(): MutableList<E>
    fun sortDescending()
}
"#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
fun f(
    viaSafeView: MutableList<String>?,
    viaReversed: MutableList<String>,
    viaSortDesc: MutableList<String>,
    viaObject: MutableList<String>,
    readOnly: MutableList<String>,
) {
    viaSafeView?.subList(0, 1)?.add("x")
    viaReversed.asReversed().add("x")
    viaSortDesc.sortDescending()
    val o = object {
        fun mutate() { viaObject.add("x") }
    }
    o.mutate()
    readOnly.size
}
"#,
    );
    db.seal_workspace();
    let func = find_kotlin_func(&db, sf, "f");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);
    for name in ["viaSafeView", "viaReversed", "viaSortDesc", "viaObject"] {
        assert!(
            res.is_mutated(binding_by_name(&bwsm.body, name)),
            "expected `{name}` to be marked mutated"
        );
    }
    assert!(res.is_read_only_candidate(binding_by_name(&bwsm.body, "readOnly")));
}
