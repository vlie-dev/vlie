// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case tests for [`collection_mutation_analysis`], [`CollectionKind`],
//! and [`CollectionMutationResult`] across Java, Kotlin, and KotlinScript.

use rustc_hash::FxHashSet;
use vlie_cfg_queries::{CollectionKind, CollectionMutationResult, collection_mutation_analysis};
use vlie_core::Language;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, FunctionLoc, function_body};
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

fn binding_by_name<'db>(body: &Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings
        .iter()
        .find(|(_, data)| data.name.as_str() == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("binding `{name}` not found"))
}

const JAVA_EXTENDED_STUBS: &str = r"
package java.util;
public interface Comparator<T> { int compare(T a, T b); }
public interface Predicate<T> { boolean test(T t); }
public interface UnaryOperator<T> { T apply(T t); }
public interface Function<T, R> { R apply(T t); }
public interface BiFunction<T, U, R> { R apply(T t, U u); }
public interface Iterator<E> { boolean hasNext(); E next(); void remove(); }
public interface ListIterator<E> extends Iterator<E> { void set(E e); void add(E e); }
public interface Collection<E> {
    int size(); boolean isEmpty(); boolean contains(Object o);
    boolean add(E e); boolean addAll(Collection<E> c);
    boolean remove(Object o); boolean removeAll(Collection<E> c);
    boolean removeIf(Predicate<E> filter); boolean retainAll(Collection<E> c);
    void clear(); Iterator<E> iterator();
}
public interface List<E> extends Collection<E> {
    E get(int index); E set(int index, E element);
    void add(int index, E element); boolean addAll(int index, Collection<E> c);
    void replaceAll(UnaryOperator<E> op); void sort(Comparator<E> c);
    List<E> subList(int from, int to); ListIterator<E> listIterator();
    ListIterator<E> listIterator(int index); List<E> reversed();
    static <E> List<E> of(E e) { return null; }
}
public class ArrayList<E> implements List<E> {
    public int size() { return 0; } public boolean isEmpty() { return true; }
    public boolean contains(Object o) { return false; }
    public boolean add(E e) { return true; } public boolean addAll(Collection<E> c) { return true; }
    public boolean remove(Object o) { return false; } public boolean removeAll(Collection<E> c) { return false; }
    public boolean removeIf(Predicate<E> filter) { return false; }
    public boolean retainAll(Collection<E> c) { return false; }
    public void clear() {} public Iterator<E> iterator() { return null; }
    public E get(int index) { return null; } public E set(int index, E element) { return null; }
    public void add(int index, E element) {} public boolean addAll(int index, Collection<E> c) { return true; }
    public void replaceAll(UnaryOperator<E> op) {} public void sort(Comparator<E> c) {}
    public List<E> subList(int from, int to) { return this; }
    public ListIterator<E> listIterator() { return null; }
    public ListIterator<E> listIterator(int index) { return null; }
    public List<E> reversed() { return this; }
    public void ensureCapacity(int min) {} public void trimToSize() {}
}
public class LinkedList<E> extends ArrayList<E> {
    public void addFirst(E e) {} public void addLast(E e) {}
    public E removeFirst() { return null; } public E removeLast() { return null; }
    public void push(E e) {} public E pop() { return null; }
    public E poll() { return null; } public boolean offer(E e) { return true; }
}
public interface Set<E> extends Collection<E> { static <E> Set<E> of(E e) { return null; } }
public class HashSet<E> implements Set<E> {
    public int size() { return 0; } public boolean isEmpty() { return true; }
    public boolean contains(Object o) { return false; }
    public boolean add(E e) { return true; } public boolean addAll(Collection<E> c) { return true; }
    public boolean remove(Object o) { return false; } public boolean removeAll(Collection<E> c) { return false; }
    public boolean removeIf(Predicate<E> filter) { return false; }
    public boolean retainAll(Collection<E> c) { return false; }
    public void clear() {} public Iterator<E> iterator() { return null; }
}
public class LinkedHashSet<E> extends HashSet<E> {}
public class TreeSet<E> extends HashSet<E> {
    public TreeSet<E> descendingSet() { return this; }
    public Set<E> headSet(E toElement) { return this; }
    public Set<E> tailSet(E fromElement) { return this; }
    public Set<E> subSet(E fromElement, E toElement) { return this; }
    public E pollFirst() { return null; } public E pollLast() { return null; }
}
public interface Map<K, V> {
    int size(); boolean isEmpty(); boolean containsKey(Object k); V get(Object k);
    V put(K k, V v); void putAll(Map<K, V> m); V putIfAbsent(K k, V v);
    V remove(Object k); boolean remove(Object k, Object v);
    V replace(K k, V v); boolean replace(K k, V oldV, V newV);
    void replaceAll(BiFunction<K, V, V> fn); V compute(K k, BiFunction<K, V, V> fn);
    V computeIfAbsent(K k, Function<K, V> fn); V computeIfPresent(K k, BiFunction<K, V, V> fn);
    V merge(K k, V v, BiFunction<V, V, V> fn); void clear();
    Set<K> keySet(); Collection<V> values(); Set<Object> entrySet();
    static <K, V> Map<K, V> of(K k, V v) { return null; }
}
public class HashMap<K, V> implements Map<K, V> {
    public int size() { return 0; } public boolean isEmpty() { return true; }
    public boolean containsKey(Object k) { return false; } public V get(Object k) { return null; }
    public V put(K k, V v) { return null; } public void putAll(Map<K, V> m) {}
    public V putIfAbsent(K k, V v) { return null; }
    public V remove(Object k) { return null; } public boolean remove(Object k, Object v) { return false; }
    public V replace(K k, V v) { return null; } public boolean replace(K k, V oldV, V newV) { return false; }
    public void replaceAll(BiFunction<K, V, V> fn) {}
    public V compute(K k, BiFunction<K, V, V> fn) { return null; }
    public V computeIfAbsent(K k, Function<K, V> fn) { return null; }
    public V computeIfPresent(K k, BiFunction<K, V, V> fn) { return null; }
    public V merge(K k, V v, BiFunction<V, V, V> fn) { return null; }
    public void clear() {} public Set<K> keySet() { return null; }
    public Collection<V> values() { return null; } public Set<Object> entrySet() { return null; }
}
public class LinkedHashMap<K, V> extends HashMap<K, V> {}
public class TreeMap<K, V> extends HashMap<K, V> {
    public TreeMap<K, V> descendingMap() { return this; }
    public Map<K, V> headMap(K toKey) { return this; }
    public Map<K, V> tailMap(K fromKey) { return this; }
    public Map<K, V> subMap(K fromKey, K toKey) { return this; }
    public Object pollFirstEntry() { return null; } public Object pollLastEntry() { return null; }
}
";

const KOTLIN_EXTENDED_STUBS: &str = r"
package kotlin.collections
interface Iterator<out T> { operator fun hasNext(): Boolean; operator fun next(): T }
interface MutableIterator<out T> : Iterator<T> { fun remove() }
interface ListIterator<out T> : Iterator<T>
interface MutableListIterator<T> : ListIterator<T>, MutableIterator<T> { fun set(e: T); fun add(e: T) }
interface Collection<out E> {
    val size: Int; fun isEmpty(): Boolean; fun contains(e: E): Boolean
    operator fun iterator(): Iterator<E>
}
interface MutableCollection<E> : Collection<E> {
    fun add(e: E): Boolean; fun addAll(c: Collection<E>): Boolean
    fun remove(e: E): Boolean; fun removeAll(c: Collection<E>): Boolean
    fun retainAll(c: Collection<E>): Boolean; fun clear()
    override fun iterator(): MutableIterator<E>
}
interface List<out E> : Collection<E> {
    operator fun get(index: Int): E
    fun subList(fromIndex: Int, toIndex: Int): List<E>
}
interface MutableList<E> : List<E>, MutableCollection<E> {
    operator fun set(index: Int, element: E): E
    fun add(index: Int, element: E); fun removeAt(index: Int): E
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<E>
    fun listIterator(): MutableListIterator<E>
}
interface Set<out E> : Collection<E>
interface MutableSet<E> : Set<E>, MutableCollection<E>
interface Map<K, out V> {
    val size: Int; fun isEmpty(): Boolean; fun containsKey(key: K): Boolean
    operator fun get(key: K): V?
}
interface MutableMap<K, V> : Map<K, V> {
    fun put(key: K, value: V): V?; fun putAll(from: Map<K, V>)
    fun remove(key: K): V?; fun clear(); operator fun set(key: K, value: V)
}
class ArrayList<E> : MutableList<E> {
    override val size: Int = 0; override fun isEmpty(): Boolean = true
    override fun contains(e: E): Boolean = false
    override fun iterator(): MutableIterator<E> = throw RuntimeException()
    override fun add(e: E): Boolean = true; override fun addAll(c: Collection<E>): Boolean = true
    override fun remove(e: E): Boolean = false; override fun removeAll(c: Collection<E>): Boolean = false
    override fun retainAll(c: Collection<E>): Boolean = false; override fun clear() {}
    override fun get(index: Int): E = throw RuntimeException()
    override fun set(index: Int, element: E): E = element
    override fun add(index: Int, element: E) {}
    override fun removeAt(index: Int): E = throw RuntimeException()
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<E> = this
    override fun listIterator(): MutableListIterator<E> = throw RuntimeException()
}
open class HashSet<E> : MutableSet<E> {
    override val size: Int = 0; override fun isEmpty(): Boolean = true
    override fun contains(e: E): Boolean = false
    override fun iterator(): MutableIterator<E> = throw RuntimeException()
    override fun add(e: E): Boolean = true; override fun addAll(c: Collection<E>): Boolean = true
    override fun remove(e: E): Boolean = false; override fun removeAll(c: Collection<E>): Boolean = false
    override fun retainAll(c: Collection<E>): Boolean = false; override fun clear() {}
}
class LinkedHashSet<E> : HashSet<E>()
class HashMap<K, V> : MutableMap<K, V> {
    override val size: Int = 0; override fun isEmpty(): Boolean = true
    override fun containsKey(key: K): Boolean = false; override fun get(key: K): V? = null
    override fun put(key: K, value: V): V? = null; override fun putAll(from: Map<K, V>) {}
    override fun remove(key: K): V? = null; override fun clear() {}
    override fun set(key: K, value: V) {}
}
fun <T> listOf(): List<T> = ArrayList()
fun <T> setOf(): Set<T> = HashSet()
fun <K, V> mapOf(): Map<K, V> = HashMap()
fun <T> mutableListOf(): MutableList<T> = ArrayList()
fun <T> mutableSetOf(): MutableSet<T> = HashSet()
fun <K, V> mutableMapOf(): MutableMap<K, V> = HashMap()
fun <T> arrayListOf(): ArrayList<T> = ArrayList()
fun <T> hashSetOf(): HashSet<T> = HashSet()
fun <T> linkedSetOf(): LinkedHashSet<T> = LinkedHashSet()
fun <K, V> hashMapOf(): HashMap<K, V> = HashMap()
operator fun <T> MutableCollection<T>.plusAssign(element: T) {}
operator fun <T> MutableCollection<T>.minusAssign(element: T) {}
operator fun <T> List<T>.plus(element: T): List<T> = this
operator fun <T> List<T>.minus(element: T): List<T> = this
fun <T> MutableList<T>.shuffle() {}
fun <T> MutableList<T>.reverse() {}
fun <T> MutableList<T>.removeFirst(): T = throw RuntimeException()
fun <K, V> MutableMap<K, V>.getOrPut(key: K, defaultValue: () -> V): V = defaultValue()
fun <T, R> List<T>.map(transform: (T) -> R): List<R> = ArrayList()
fun <T> List<T>.filter(predicate: (T) -> Boolean): List<T> = this
fun <T> Collection<T>.forEach(action: (T) -> Unit) {}
";

#[test]
fn java_concrete_subtypes_factory_methods_and_non_collections() {
    let default_res: CollectionMutationResult<'_> = CollectionMutationResult::default();
    assert!(default_res.collection_locals.is_empty());
    assert!(default_res.mutated_locals.is_empty());

    let mut kinds = FxHashSet::default();
    kinds.insert(CollectionKind::List);
    kinds.insert(CollectionKind::Set);
    kinds.insert(CollectionKind::Map);
    assert_eq!(kinds.len(), 3);

    let mut db = TestDb::new();
    db.add_java(JAVA_EXTENDED_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;
class MidSet<E> extends HashSet<E> {}
class LeafSet<E> extends MidSet<E> {}
class Bag { public void add(String s) {} }
class C {
    void noCollections(int n, String text) {
        Bag bag = new Bag();
        bag.add(text);
        int m = n + 1;
    }
    void classify() {
        LinkedList<String> linked = new LinkedList<String>();
        TreeSet<String> treeSet = new TreeSet<String>();
        LinkedHashSet<String> linkedSet = new LinkedHashSet<String>();
        HashMap<String, String> hashMap = new HashMap<String, String>();
        LinkedHashMap<String, String> linkedMap = new LinkedHashMap<String, String>();
        TreeMap<String, String> treeMap = new TreeMap<String, String>();
        List<String> ofList = List.of("a");
        Set<String> ofSet = Set.of("b");
        Map<String, String> ofMap = Map.of("k", "v");
        LeafSet<String> deepSet = new LeafSet<String>();
        Bag bag = new Bag();
        String plain = "hi";
        int count = linked.size() + treeSet.size() + linkedSet.size()
            + hashMap.size() + linkedMap.size() + treeMap.size()
            + ofList.size() + ofSet.size() + ofMap.size() + deepSet.size();
        bag.add(plain);
    }
}
"#,
    );
    db.seal_workspace();

    let no_col_func = find_java_func(&db, sf, ".noCollections");
    let no_col_bwsm = function_body(db.db(), no_col_func);
    let no_col_res = collection_mutation_analysis(db.db(), no_col_func);
    assert!(no_col_res.collection_locals.is_empty());
    assert!(no_col_res.mutated_locals.is_empty());
    let bag_b = binding_by_name(&no_col_bwsm.body, "bag");
    assert!(!no_col_res.is_mutated(bag_b));
    assert!(!no_col_res.is_read_only_candidate(bag_b));

    let func = find_java_func(&db, sf, ".classify");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for (name, kind) in [
        ("linked", CollectionKind::List),
        ("treeSet", CollectionKind::Set),
        ("linkedSet", CollectionKind::Set),
        ("hashMap", CollectionKind::Map),
        ("linkedMap", CollectionKind::Map),
        ("treeMap", CollectionKind::Map),
        ("ofList", CollectionKind::List),
        ("ofSet", CollectionKind::Set),
        ("ofMap", CollectionKind::Map),
        ("deepSet", CollectionKind::Set),
    ] {
        let b = binding_by_name(&bwsm.body, name);
        assert_eq!(
            res.collection_locals.get(&b),
            Some(&kind),
            "kind for `{name}`"
        );
        assert!(
            res.is_read_only_candidate(b),
            "`{name}` should be read-only"
        );
        assert!(!res.is_mutated(b), "`{name}` should not be mutated");
    }

    for non_col in ["bag", "plain", "count"] {
        let b = binding_by_name(&bwsm.body, non_col);
        assert!(!res.collection_locals.contains_key(&b));
        assert!(!res.is_read_only_candidate(b));
        assert!(!res.is_mutated(b));
    }
}

#[test]
fn java_list_set_and_map_mutators_cover_all_families() {
    let mut db = TestDb::new();
    db.add_java(JAVA_EXTENDED_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;
class C {
    void mutateAll(
        List<String> src, Map<String, String> srcMap, Predicate<String> pred,
        UnaryOperator<String> op, Comparator<String> cmp,
        Function<String, String> fn, BiFunction<String, String, String> bifn
    ) {
        ArrayList<String> lAddAll = new ArrayList<String>(); lAddAll.addAll(src);
        ArrayList<String> lRemoveIf = new ArrayList<String>(); lRemoveIf.removeIf(pred);
        ArrayList<String> lRetainAll = new ArrayList<String>(); lRetainAll.retainAll(src);
        ArrayList<String> lReplaceAll = new ArrayList<String>(); lReplaceAll.replaceAll(op);
        ArrayList<String> lSort = new ArrayList<String>(); lSort.sort(cmp);
        ArrayList<String> lSet = new ArrayList<String>(); lSet.set(0, "a");
        LinkedList<String> lQueue = new LinkedList<String>(); lQueue.offer("a");
        ArrayList<String> lCapacity = new ArrayList<String>(); lCapacity.ensureCapacity(16);
        HashSet<String> sAddAll = new HashSet<String>(); sAddAll.addAll(src);
        HashSet<String> sRemoveIf = new HashSet<String>(); sRemoveIf.removeIf(pred);
        HashSet<String> sRetainAll = new HashSet<String>(); sRetainAll.retainAll(src);
        TreeSet<String> sPoll = new TreeSet<String>(); sPoll.pollFirst();
        HashMap<String, String> mPutAll = new HashMap<String, String>(); mPutAll.putAll(srcMap);
        HashMap<String, String> mCompute = new HashMap<String, String>(); mCompute.compute("k", bifn);
        HashMap<String, String> mComputeIfAbsent = new HashMap<String, String>();
        mComputeIfAbsent.computeIfAbsent("k", fn);
        HashMap<String, String> mComputeIfPresent = new HashMap<String, String>();
        mComputeIfPresent.computeIfPresent("k", bifn);
        HashMap<String, String> mMerge = new HashMap<String, String>(); mMerge.merge("k", "v", bifn);
        HashMap<String, String> mReplace = new HashMap<String, String>(); mReplace.replace("k", "a", "b");
        HashMap<String, String> mRemove2 = new HashMap<String, String>(); mRemove2.remove("k", "v");
        TreeMap<String, String> mPollEntry = new TreeMap<String, String>(); mPollEntry.pollLastEntry();
        boolean c1 = src.contains("a");
        boolean c2 = srcMap.containsKey("k");
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_java_func(&db, sf, ".mutateAll");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for mut_name in [
        "lAddAll",
        "lRemoveIf",
        "lRetainAll",
        "lReplaceAll",
        "lSort",
        "lSet",
        "lQueue",
        "lCapacity",
        "sAddAll",
        "sRemoveIf",
        "sRetainAll",
        "sPoll",
        "mPutAll",
        "mCompute",
        "mComputeIfAbsent",
        "mComputeIfPresent",
        "mMerge",
        "mReplace",
        "mRemove2",
        "mPollEntry",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
        assert!(!res.is_read_only_candidate(b));
    }
    for ro in ["src", "srcMap"] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(res.is_read_only_candidate(b), "expected `{ro}` read-only");
    }
}

#[test]
fn java_view_chains_list_iterator_and_cast_unwrapping() {
    let mut db = TestDb::new();
    db.add_java(JAVA_EXTENDED_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;
class C {
    void views() {
        ArrayList<String> viaListIterSet = new ArrayList<String>();
        viaListIterSet.listIterator().set("a");
        ArrayList<String> viaListIterAdd = new ArrayList<String>();
        viaListIterAdd.listIterator(0).add("b");
        ArrayList<String> viaSubList = new ArrayList<String>();
        viaSubList.subList(0, 1).clear();
        ArrayList<String> viaReversed = new ArrayList<String>();
        viaReversed.reversed().add("c");
        TreeSet<String> viaDescSet = new TreeSet<String>();
        viaDescSet.descendingSet().clear();
        TreeSet<String> viaHeadSet = new TreeSet<String>();
        viaHeadSet.headSet("m").clear();
        TreeSet<String> viaSubSet = new TreeSet<String>();
        viaSubSet.subSet("a", "z").remove("b");
        TreeMap<String, String> viaDescEntryIter = new TreeMap<String, String>();
        viaDescEntryIter.descendingMap().entrySet().iterator().remove();
        HashMap<String, String> viaValues = new HashMap<String, String>();
        viaValues.values().clear();
        List<String> viaCast = new ArrayList<String>();
        ((ArrayList<String>) viaCast).trimToSize();
        ArrayList<String> readOnlyView = new ArrayList<String>();
        int s = readOnlyView.subList(0, 1).size();
        boolean has = readOnlyView.iterator().hasNext();
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_java_func(&db, sf, ".views");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for mut_name in [
        "viaListIterSet",
        "viaListIterAdd",
        "viaSubList",
        "viaReversed",
        "viaDescSet",
        "viaHeadSet",
        "viaSubSet",
        "viaDescEntryIter",
        "viaValues",
        "viaCast",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
    }
    let ro = binding_by_name(&bwsm.body, "readOnlyView");
    assert!(res.is_read_only_candidate(ro));
    assert!(!res.is_mutated(ro));
}

#[test]
fn java_escape_aliasing_reassignment_try_catch_and_local_classes() {
    let mut db = TestDb::new();
    db.add_java(JAVA_EXTENDED_STUBS);
    let (sf, _) = db.add_java(
        r#"
import java.util.*;
class Holder {
    List<String> field;
    Holder(List<String> xs) { this.field = xs; }
}
class C {
    interface R { void run(); }
    List<String> saved;
    void consume(List<String> xs) {}
    void mayThrow() throws RuntimeException {}

    List<String> paths(List<String> other) {
        ArrayList<String> passedArg = new ArrayList<String>();
        consume(passedArg);
        ArrayList<String> ctorArg = new ArrayList<String>();
        Holder h = new Holder(ctorArg);
        ArrayList<String> storedField = new ArrayList<String>();
        this.saved = storedField;
        List<String> rebound = new ArrayList<String>();
        rebound = other;

        ArrayList<String> aliasedSource = new ArrayList<String>();
        ArrayList<String> aliasTarget = aliasedSource;
        aliasTarget.add("viaAlias");

        ArrayList<String> mutatedInCatch = new ArrayList<String>();
        try { mayThrow(); } catch (RuntimeException e) { mutatedInCatch.add("caught"); }

        ArrayList<String> mutatedInLocalClass = new ArrayList<String>();
        class LocalHelper { void go() { mutatedInLocalClass.add("local"); } }

        ArrayList<String> mutatedInNestedLocal = new ArrayList<String>();
        class OuterLocal {
            class InnerLocal { void go() { mutatedInNestedLocal.clear(); } }
        }

        ArrayList<String> deadLocalBodyTarget = new ArrayList<String>();
        class DeadBodyLocal {
            void go() { return; deadLocalBodyTarget.add("unreachable"); }
        }

        ArrayList<String> returnedList = new ArrayList<String>();
        ArrayList<String> deadAnonTarget = new ArrayList<String>();
        return returnedList;

        R deadAnon = new R() { public void run() { deadAnonTarget.add("dead"); } };
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_java_func(&db, sf, ".paths");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for mut_name in [
        "aliasTarget",
        "mutatedInCatch",
        "mutatedInLocalClass",
        "mutatedInNestedLocal",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(res.is_mutated(b), "expected `{mut_name}` to be mutated");
    }
    for ro in [
        "other",
        "passedArg",
        "ctorArg",
        "storedField",
        "rebound",
        "aliasedSource",
        "returnedList",
        "deadLocalBodyTarget",
        "deadAnonTarget",
    ] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(
            res.is_read_only_candidate(b),
            "expected `{ro}` to remain read-only candidate"
        );
    }
}

#[test]
fn kotlin_factories_operators_scope_functions_and_inner_objects() {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_EXTENDED_STUBS);
    let (sf, _) = db.add_kotlin(
        r#"
import kotlin.collections.*
inline fun <T> T.alsoDo(block: (T) -> Unit): T { block(this); return this }
inline fun <T, R> T.letDo(block: (T) -> R): R = block(this)
fun consume(xs: MutableList<String>) {}

class K {
    var field: MutableList<String>? = null
    fun check(nullableList: MutableList<String>?): MutableList<String> {
        val mList = mutableListOf<String>(); mList += "a"
        val mSet = mutableSetOf<String>(); mSet -= "b"
        val mMap = mutableMapOf<String, Int>(); mMap["k"] = 1
        val aList = arrayListOf<String>(); aList[0] = "x"
        val hMap = hashMapOf<String, Int>(); hMap.getOrPut("k") { 42 }
        val hSet = hashSetOf<String>(); hSet.add("s")
        val lSet = linkedSetOf<String>(); lSet.clear()

        val intList = mutableListOf<Int>(); intList[0] += 1
        val extShuffle = mutableListOf<String>(); extShuffle.shuffle()
        val extReverse = mutableListOf<String>(); extReverse.reverse()
        val extRemoveFirst = mutableListOf<String>(); extRemoveFirst.removeFirst()
        nullableList!!.add("asserted")

        val readOnlyOps = listOf<String>()
        val s1 = readOnlyOps.size; val s2 = readOnlyOps.isEmpty()
        val s3 = readOnlyOps.contains("a"); val s4 = readOnlyOps[0]
        val mapped = readOnlyOps.map { it }
        val filtered = readOnlyOps.filter { true }
        readOnlyOps.forEach { }
        val roSet = setOf<String>(); val roMap = mapOf<String, Int>()
        val sm = roSet.size + roMap.size

        var reboundVal: List<String> = listOf()
        reboundVal += "x"; reboundVal -= "y"

        val scopeSource = mutableListOf<String>()
        scopeSource.alsoDo { alsoParam: MutableList<String> -> alsoParam.add("inAlso") }
        scopeSource.letDo { letParam: MutableList<String> -> letParam.clear() }

        val capturedIndex = mutableListOf<String>()
        val capturedPlus = mutableListOf<String>()
        val mutator = object {
            fun run() { capturedIndex[0] = "v"; capturedPlus += "w" }
        }
        mutator.run()

        val escapedCall = mutableListOf<String>(); consume(escapedCall)
        val escapedField = mutableListOf<String>(); field = escapedField
        val aliasOrig = mutableListOf<String>()
        val aliasCopy = aliasOrig; aliasCopy.add("z")
        val escapedReturn = mutableListOf<String>()
        return escapedReturn
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_kotlin_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = collection_mutation_analysis(db.db(), func);

    for (name, kind) in [
        ("mList", CollectionKind::List),
        ("mSet", CollectionKind::Set),
        ("mMap", CollectionKind::Map),
        ("aList", CollectionKind::List),
        ("hMap", CollectionKind::Map),
        ("hSet", CollectionKind::Set),
        ("lSet", CollectionKind::Set),
        ("intList", CollectionKind::List),
        ("readOnlyOps", CollectionKind::List),
        ("roSet", CollectionKind::Set),
        ("roMap", CollectionKind::Map),
        ("alsoParam", CollectionKind::List),
        ("letParam", CollectionKind::List),
    ] {
        let b = binding_by_name(&bwsm.body, name);
        assert_eq!(
            res.collection_locals.get(&b),
            Some(&kind),
            "kind for `{name}`"
        );
    }

    for mut_name in [
        "mList",
        "mSet",
        "mMap",
        "aList",
        "hMap",
        "hSet",
        "lSet",
        "intList",
        "extShuffle",
        "extReverse",
        "extRemoveFirst",
        "nullableList",
        "alsoParam",
        "letParam",
        "capturedIndex",
        "capturedPlus",
        "aliasCopy",
    ] {
        let b = binding_by_name(&bwsm.body, mut_name);
        assert!(
            res.is_mutated(b),
            "expected Kotlin `{mut_name}` to be mutated"
        );
    }

    for ro in [
        "readOnlyOps",
        "mapped",
        "filtered",
        "roSet",
        "roMap",
        "reboundVal",
        "scopeSource",
        "escapedCall",
        "escapedField",
        "aliasOrig",
        "escapedReturn",
    ] {
        let b = binding_by_name(&bwsm.body, ro);
        assert!(
            res.is_read_only_candidate(b),
            "expected Kotlin `{ro}` to be read-only candidate"
        );
    }
}

#[test]
fn incremental_removal_of_mutation_and_kotlin_script_support() {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_EXTENDED_STUBS);
    let (sf, _) = db.add_file_lang(
        r#"
import kotlin.collections.*
fun scriptCheck(xs: MutableList<String>) { xs.add("first") }
"#,
        Language::KotlinScript,
    );
    db.seal_workspace();

    let inspect = |db: &TestDb| {
        let func = find_kotlin_func(db, sf, "scriptCheck");
        let bwsm = function_body(db.db(), func);
        let res = collection_mutation_analysis(db.db(), func);
        let xs = binding_by_name(&bwsm.body, "xs");
        (
            res.collection_locals.get(&xs).copied(),
            res.is_mutated(xs),
            res.is_read_only_candidate(xs),
        )
    };
    assert_eq!(inspect(&db), (Some(CollectionKind::List), true, false));

    db.set_file_text(
        sf,
        r"
import kotlin.collections.*
fun scriptCheck(xs: MutableList<String>) { val n = xs.size }
",
    );
    assert_eq!(inspect(&db), (Some(CollectionKind::List), false, true));

    db.set_file_text(
        sf,
        r#"
import kotlin.collections.*
fun scriptCheck(xs: MutableList<String>) { xs[0] = "updated" }
"#,
    );
    assert_eq!(inspect(&db), (Some(CollectionKind::List), true, false));
}
