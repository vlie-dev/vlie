// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental revalidation, memoization, LRU eviction, and `UsageContext`
//! tests for `vlie_analysis_references::references`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rowan::{TextRange, TextSize};
use vlie_analysis_references::references::{
    ReferenceKind, UsageContext, ValueNullness, file_references, file_references_with_contexts,
    set_memo_capacity,
};
use vlie_analysis_symbols::navigation::{declaration_symbol, symbol_at};
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId, VlieDatabase};

fn offset_of(source: &str, needle: &str) -> TextSize {
    let byte = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found in:\n{source}"));
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

fn nth_offset(source: &str, needle: &str, n: usize) -> TextSize {
    let byte = source
        .match_indices(needle)
        .nth(n)
        .unwrap_or_else(|| panic!("occurrence #{n} of {needle:?} not found in:\n{source}"))
        .0;
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

fn range_at(source: &str, needle: &str, len: usize) -> TextRange {
    let start = offset_of(source, needle);
    TextRange::at(start, TextSize::try_from(len).expect("len fits"))
}

fn nth_range(source: &str, needle: &str, n: usize, len: usize) -> TextRange {
    let start = nth_offset(source, needle, n);
    TextRange::at(start, TextSize::try_from(len).expect("len fits"))
}

fn type_id_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    source: &str,
    needle: &str,
) -> TypeId<'db> {
    match symbol_at(db, file, offset_of(source, needle)) {
        Some(DefKind::Type(tid)) => tid,
        _ => panic!("expected Type at {needle:?}"),
    }
}

/// A tracked diagnostic-style query that resolves a method declared in
/// `definition` and counts its references inside `consumer`'s `file_references`.
#[salsa::tracked(returns(copy))]
fn external_uses(db: &dyn Db, definition: SourceFile, consumer: SourceFile) -> usize {
    let content = definition.content(db);
    let Some(byte) = content.find("ping(") else {
        return 0;
    };
    let root = vlie_parse_queries::queries::full_cst(db, definition).cst();
    let Some(token) = vlie_parse_queries::positioning::token_at_offset(
        &root,
        TextSize::try_from(byte).expect("offset fits"),
    )
    .right_biased() else {
        return 0;
    };
    let Some(symbol) = declaration_symbol(db, definition, &token) else {
        return 0;
    };
    file_references(db, consumer).of(&symbol).len()
}

#[test]
fn diagnostic_stage_reads_and_revalidates_another_files_index() {
    let executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&executions);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").contains("external_uses")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let def_v1 = "package p;\npublic class Target {\n    public static void ping() {}\n}\n";
    let use_v1 =
        "package q;\nimport p.Target;\nclass Consumer {\n    void run() { Target.ping(); }\n}\n";
    let (def_file, _) = db.add_java(def_v1);
    let (use_file, _) = db.add_java(use_v1);
    db.seal_workspace();

    assert_eq!(external_uses(db.db(), def_file, use_file), 1);
    let after_first = executions.load(Ordering::Relaxed);
    assert_eq!(after_first, 1);

    // Repeated query with no edits hits the Salsa memo without re-executing.
    assert_eq!(external_uses(db.db(), def_file, use_file), 1);
    assert_eq!(executions.load(Ordering::Relaxed), after_first);

    // Editing the consumer file revalidates and reports the new call count.
    let use_v2 = "\
package q;
import p.Target;
class Consumer {
    void run() { Target.ping(); Target.ping(); }
}
";
    db.set_file_text(use_file, use_v2);
    assert_eq!(external_uses(db.db(), def_file, use_file), 2);
    assert!(executions.load(Ordering::Relaxed) > after_first);

    // Renaming the declaration in `def_file` invalidates `external_uses` and `consumer`'s index.
    let def_v2 = "package p;\npublic class Target {\n    public static void pong() {}\n}\n";
    db.set_file_text(def_file, def_v2);
    assert_eq!(external_uses(db.db(), def_file, use_file), 0);

    // Restoring `ping()` in `def_file` re-establishes the 2 references in `use_file`.
    db.set_file_text(def_file, def_v1);
    assert_eq!(external_uses(db.db(), def_file, use_file), 2);
}

#[test]
fn file_references_memoizes_and_evicts_under_set_memo_capacity() {
    let executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&executions);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").contains("file_references")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let (f1, _) = db.add_java("class A { int x; int get() { return x; } }\n");
    let (f2, _) = db.add_java("class B { int y; int get() { return y; } }\n");
    let (f3, _) = db.add_java("class C { int z; int get() { return z; } }\n");
    db.seal_workspace();

    // Repeated calls share the exact same `Arc<FileReferences>` allocation.
    let first_snapshot = {
        let first = file_references(db.db(), f1);
        let second = file_references(db.db(), f1);
        assert!(Arc::ptr_eq(&first, &second));
        let mut snap: Vec<_> = first
            .iter()
            .flat_map(|(_, uses)| uses.iter().copied())
            .collect();
        snap.sort_by_key(|&(r, k)| (r.start(), r.end(), k as u8));
        snap
    };
    let count_after_hit = executions.load(Ordering::Relaxed);
    assert_eq!(count_after_hit, 1);

    // Shrink the LRU capacity to 1, query two other files, and run `gc_sweep`
    // so Salsa evicts `f1` from the LRU table.
    set_memo_capacity(db.db_mut(), 1);
    {
        let refs2 = file_references(db.db(), f2);
        let refs3 = file_references(db.db(), f3);
        assert!(refs2.iter().count() > 0);
        assert!(refs3.iter().count() > 0);
    }
    db.db_mut().gc_sweep();
    {
        // Re-querying `f1` recomputes an equal index after eviction.
        let recomputed = file_references(db.db(), f1);
        let mut recomputed_snap: Vec<_> = recomputed
            .iter()
            .flat_map(|(_, uses)| uses.iter().copied())
            .collect();
        recomputed_snap.sort_by_key(|&(r, k)| (r.start(), r.end(), k as u8));
        assert_eq!(first_snapshot, recomputed_snap);
    }
    assert!(executions.load(Ordering::Relaxed) >= count_after_hit + 3);

    // Raising the capacity back retains multiple files concurrently.
    set_memo_capacity(db.db_mut(), 8);
    let f1_cached = file_references(db.db(), f1);
    let f2_cached = file_references(db.db(), f2);
    assert!(Arc::ptr_eq(&f1_cached, &file_references(db.db(), f1)));
    assert!(Arc::ptr_eq(&f2_cached, &file_references(db.db(), f2)));
}

#[test]
fn editing_target_declaration_invalidates_dependent_but_preserves_unrelated_file() {
    let executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&executions);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").contains("file_references")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let target_v1 = "package p;\npublic class Target {\n    public void work() {}\n}\n";
    let dep_src =
        "package q;\nimport p.Target;\nclass Dependent {\n    void go(Target t) { t.work(); }\n}\n";
    let unrel_src =
        "package r;\nclass Unrelated {\n    int count = 1;\n    int read() { return count; }\n}\n";
    let (target_file, _) = db.add_java(target_v1);
    let (dep_file, _) = db.add_java(dep_src);
    let (unrel_file, _) = db.add_java(unrel_src);
    db.seal_workspace();

    let dep_before_count = {
        let work_sym =
            symbol_at(db.db(), target_file, offset_of(target_v1, "work()")).expect("work symbol");
        let dep_before = file_references(db.db(), dep_file);
        let unrel_before = file_references(db.db(), unrel_file);
        assert_eq!(dep_before.of(&work_sym).len(), 1);
        assert!(unrel_before.iter().count() > 0);
        assert_eq!(executions.load(Ordering::Relaxed), 2);
        dep_before.iter().map(|(_, u)| u.len()).sum::<usize>()
    };

    // Rename `work` to `execute`: `dep_file` re-executes once, `unrel_file` stays memoized.
    let target_v2 = "package p;\npublic class Target {\n    public void execute() {}\n}\n";
    db.set_file_text(target_file, target_v2);
    {
        let exec_sym = symbol_at(db.db(), target_file, offset_of(target_v2, "execute()"))
            .expect("execute symbol");
        let dep_after = file_references(db.db(), dep_file);
        assert_eq!(executions.load(Ordering::Relaxed), 3);
        assert!(dep_after.iter().map(|(_, u)| u.len()).sum::<usize>() < dep_before_count);
        assert_eq!(dep_after.of(&exec_sym).len(), 0);
        let unrel_after = file_references(db.db(), unrel_file);
        assert!(unrel_after.iter().count() > 0);
        assert_eq!(executions.load(Ordering::Relaxed), 3);
    }

    // Edit `Unrelated` body: `unrel_file` re-executes once, `dep_file` stays memoized.
    let unrel_v2 = "package r;\nclass Unrelated {\n    int count = 1;\n    int read() { return count + count; }\n}\n";
    db.set_file_text(unrel_file, unrel_v2);
    let count_sym =
        symbol_at(db.db(), unrel_file, offset_of(unrel_v2, "count =")).expect("count symbol");
    let unrel_updated = file_references(db.db(), unrel_file);
    assert_eq!(unrel_updated.of(&count_sym).len(), 2);
    assert_eq!(executions.load(Ordering::Relaxed), 4);
    let dep_cached = file_references(db.db(), dep_file);
    assert!(dep_cached.iter().count() > 0);
    assert_eq!(executions.load(Ordering::Relaxed), 4);
}

#[test]
fn editing_file_body_and_docs_updates_references_incrementally_in_java_and_kotlin() {
    let java_v1 = "\
class Counter {
    int n;
    int step() { return n; }
}
";
    let java_v2 = "\
class Counter {
    int n;
    /** Updates {@link #n}. */
    void step() { n = 5; }
}
";
    let kt_v1 = "\
class Item { fun id(): Int = 1 }
fun inspect(x: Item?): Item? {
    val y = x
    return y
}
";
    let kt_v2 = "\
class Item { fun id(): Int = 1 }
fun inspect(x: Item?): Int {
    return if (x != null) x.id() else 0
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_v1);
    let (kt_file, _) = db.add_kotlin(kt_v1);
    db.seal_workspace();

    let n_v1 = symbol_at(db.db(), java_file, offset_of(java_v1, "n;")).expect("n");
    let jrefs_v1 = file_references(db.db(), java_file);
    assert_eq!(
        jrefs_v1.of(&n_v1),
        &[(range_at(java_v1, "n; }", 1), ReferenceKind::Read)]
    );
    assert!(jrefs_v1.documentation_of(&n_v1).is_empty());

    db.set_file_text(java_file, java_v2);
    let n_v2 = symbol_at(db.db(), java_file, offset_of(java_v2, "n;")).expect("n");
    let jrefs_v2 = file_references(db.db(), java_file);
    assert_eq!(
        jrefs_v2.of(&n_v2),
        &[(range_at(java_v2, "n = 5", 1), ReferenceKind::Write)]
    );
    assert_eq!(jrefs_v2.documentation_of(&n_v2).len(), 1);

    let krefs_v1 = file_references(db.db(), kt_file);
    let x_read_v1 = TextRange::at(
        offset_of(kt_v1, "= x") + TextSize::from(2),
        TextSize::from(1),
    );
    assert!(
        krefs_v1
            .nullness()
            .any(|(r, n)| r == x_read_v1 && n == ValueNullness::Nullable)
    );
    assert_eq!(krefs_v1.smart_casts().count(), 0);

    db.set_file_text(kt_file, kt_v2);
    let krefs_v2 = file_references(db.db(), kt_file);
    let x_cast_v2 = range_at(kt_v2, "x.id()", 1);
    assert!(krefs_v2.smart_casts().any(|r| r == x_cast_v2));
    assert!(!krefs_v2.nullness().any(|(r, _)| r == x_cast_v2));
}

#[test]
fn usage_contexts_java_unqualified_and_qualified_receivers() {
    let src = "\
interface Runner { void run(); }
class Box {
    int value;
    void work() {}
    static void helper() {}
}
class Service {
    int own;
    void localWork() {}
    void execute(Box box) {
        localWork();
        int a = own;
        box.work();
        int b = box.value;
        Runner r;
        r = box::work;
        Runner r2 = box::work;
        Box.helper();
    }
}
";
    let (mut db, file) = TestDb::single_java(src);
    db.seal_workspace();

    let runner_tid = type_id_at(db.db(), file, src, "Runner {");
    let box_tid = type_id_at(db.db(), file, src, "Box {");
    let service_tid = type_id_at(db.db(), file, src, "Service {");

    let (refs, contexts) = file_references_with_contexts(db.db(), file);
    assert!(refs == *file_references(db.db(), file));

    let local_work = range_at(src, "localWork();", 9);
    let own_read = TextRange::at(
        offset_of(src, "= own;") + TextSize::from(2),
        TextSize::from(3),
    );
    let box_work = TextRange::at(
        offset_of(src, "box.work()") + TextSize::from(4),
        TextSize::from(4),
    );
    let box_value = TextRange::at(
        offset_of(src, "box.value;") + TextSize::from(4),
        TextSize::from(5),
    );
    let box_mref_assign = TextRange::at(
        offset_of(src, "r = box::work;") + TextSize::from(9),
        TextSize::from(4),
    );
    let box_mref_init = TextRange::at(
        offset_of(src, "r2 = box::work;") + TextSize::from(10),
        TextSize::from(4),
    );
    let box_local_read = range_at(src, "box.work()", 3);

    assert_eq!(
        contexts.get(&local_work),
        Some(&UsageContext {
            receiver: Some(service_tid),
            expected: None,
        })
    );
    assert_eq!(
        contexts.get(&own_read),
        Some(&UsageContext {
            receiver: Some(service_tid),
            expected: None,
        })
    );
    assert_eq!(
        contexts.get(&box_work),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: None,
        })
    );
    assert_eq!(
        contexts.get(&box_value),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: None,
        })
    );
    assert_eq!(
        contexts.get(&box_mref_assign),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: None,
        })
    );
    assert_eq!(
        contexts.get(&box_mref_init),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(runner_tid),
        })
    );
    // A local variable receiver has no member receiver and no expected class, so it is omitted.
    assert!(!contexts.contains_key(&box_local_read));
    assert!(contexts.values().all(|ctx| *ctx != UsageContext::default()));
}

#[test]
fn usage_contexts_java_call_constructor_varargs_and_typed_local_expected() {
    let src = "\
class Param {}
class Other {}
class Wrapper {
    Wrapper(Param p) {}
}
class Sink {
    void accept(Param p) {}
    void acceptMany(Other first, Param... rest) {}
}
class Caller {
    void run(Sink sink, Param p, Other o) {
        sink.accept(p);
        Wrapper w = new Wrapper(p);
        sink.acceptMany(o, p, p);
        Param explicitLocal = p;
        var inferredLocal = p;
    }
}
";
    let (mut db, file) = TestDb::single_java(src);
    db.seal_workspace();

    let param_tid = type_id_at(db.db(), file, src, "Param {");
    let other_tid = type_id_at(db.db(), file, src, "Other {");
    let wrapper_tid = type_id_at(db.db(), file, src, "Wrapper {");

    let (refs, contexts) = file_references_with_contexts(db.db(), file);
    assert!(refs == *file_references(db.db(), file));

    let arg_accept = TextRange::at(
        offset_of(src, "accept(p)") + TextSize::from(7),
        TextSize::from(1),
    );
    let arg_new = TextRange::at(
        offset_of(src, "Wrapper(p)") + TextSize::from(8),
        TextSize::from(1),
    );
    let arg_first = TextRange::at(
        offset_of(src, "acceptMany(o, p, p)") + TextSize::from(11),
        TextSize::from(1),
    );
    let arg_var_0 = TextRange::at(
        offset_of(src, "acceptMany(o, p, p)") + TextSize::from(14),
        TextSize::from(1),
    );
    let arg_var_1 = TextRange::at(
        offset_of(src, "acceptMany(o, p, p)") + TextSize::from(17),
        TextSize::from(1),
    );
    let init_explicit = TextRange::at(
        offset_of(src, "explicitLocal = p") + TextSize::from(16),
        TextSize::from(1),
    );
    let init_inferred = TextRange::at(
        offset_of(src, "inferredLocal = p") + TextSize::from(16),
        TextSize::from(1),
    );
    let new_ctor = range_at(src, "Wrapper(p)", 7);

    assert_eq!(
        contexts.get(&arg_accept),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        contexts.get(&arg_new),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        contexts.get(&arg_first),
        Some(&UsageContext {
            receiver: None,
            expected: Some(other_tid),
        })
    );
    // Both the first and second varargs arguments clamp to the final parameter's class.
    assert_eq!(
        contexts.get(&arg_var_0),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        contexts.get(&arg_var_1),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        contexts.get(&init_explicit),
        Some(&UsageContext {
            receiver: None,
            expected: Some(param_tid),
        })
    );
    assert_eq!(
        contexts.get(&new_ctor),
        Some(&UsageContext {
            receiver: None,
            expected: Some(wrapper_tid),
        })
    );
    // `var inferredLocal = p;` has `type_ref: None`, so no expected class is recorded.
    assert!(!contexts.contains_key(&init_inferred));
}

#[test]
fn usage_contexts_combines_receiver_and_expected_and_omits_empty_contexts() {
    let src = "\
class Target {}
class Box {
    Target item;
    Target make() { return item; }
}
class Host {
    Target own;
    Target produce() { return own; }
    void consume(Target t) {}
    void test(Box box, int n) {
        consume(box.item);
        consume(box.make());
        consume(own);
        consume(produce());
        Target copy = box.item;
        int m = n;
    }
}
";
    let (mut db, file) = TestDb::single_java(src);
    db.seal_workspace();

    let target_tid = type_id_at(db.db(), file, src, "Target {");
    let box_tid = type_id_at(db.db(), file, src, "Box {");
    let host_tid = type_id_at(db.db(), file, src, "Host {");

    let (_, contexts) = file_references_with_contexts(db.db(), file);

    let box_item_arg = TextRange::at(
        offset_of(src, "consume(box.item)") + TextSize::from(12),
        TextSize::from(4),
    );
    let box_make_arg = TextRange::at(
        offset_of(src, "consume(box.make())") + TextSize::from(12),
        TextSize::from(4),
    );
    let own_arg = TextRange::at(
        offset_of(src, "consume(own)") + TextSize::from(8),
        TextSize::from(3),
    );
    let produce_arg = TextRange::at(
        offset_of(src, "consume(produce())") + TextSize::from(8),
        TextSize::from(7),
    );
    let box_item_init = TextRange::at(
        offset_of(src, "copy = box.item") + TextSize::from(11),
        TextSize::from(4),
    );
    let primitive_init = TextRange::at(
        offset_of(src, "int m = n;") + TextSize::from(8),
        TextSize::from(1),
    );

    assert_eq!(
        contexts.get(&box_item_arg),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(target_tid),
        })
    );
    assert_eq!(
        contexts.get(&box_make_arg),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(target_tid),
        })
    );
    assert_eq!(
        contexts.get(&own_arg),
        Some(&UsageContext {
            receiver: Some(host_tid),
            expected: Some(target_tid),
        })
    );
    assert_eq!(
        contexts.get(&produce_arg),
        Some(&UsageContext {
            receiver: Some(host_tid),
            expected: Some(target_tid),
        })
    );
    assert_eq!(
        contexts.get(&box_item_init),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(target_tid),
        })
    );
    // Primitive local initializer yields no class and no receiver, so it is omitted.
    assert!(!contexts.contains_key(&primitive_init));
    assert!(contexts.values().all(|ctx| *ctx != UsageContext::default()));
}

#[test]
fn usage_contexts_cross_file_java_and_kotlin_with_parity_and_invalidation() {
    let item_src = "package lib;\npublic class Item {}\n";
    let alt_src = "package lib;\npublic class Alt {}\n";
    let box_v1 = "\
package lib;
public class Box {
    public Item field;
    public Item fetch() { return field; }
}
";
    let kt_src = "\
package app
import lib.Box
import lib.Item
class Holder(val held: Item)
fun topNote() {}
fun topLevel(x: Item) {
    topNote()
    Holder(x)
}
class KtService {
    val localItem: Item = Item()
    fun takeItem(x: Item) {}
    fun useBox(box: Box) {
        takeItem(box.field)
        takeItem(box.fetch())
        takeItem(localItem)
        val explicit: Item = localItem
        val implicit = localItem
    }
}
";
    let mut db = TestDb::new();
    let (item_file, _) = db.add_java(item_src);
    let (alt_file, _) = db.add_java(alt_src);
    let (box_file, _) = db.add_java(box_v1);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    {
        let item_tid = type_id_at(db.db(), item_file, item_src, "Item {");
        let box_tid = type_id_at(db.db(), box_file, box_v1, "Box {");
        let service_tid = type_id_at(db.db(), kt_file, kt_src, "KtService {");

        let (refs, contexts) = file_references_with_contexts(db.db(), kt_file);
        assert!(refs == *file_references(db.db(), kt_file));

        let top_note = range_at(kt_src, "topNote()", 7);
        let ctor_arg = TextRange::at(
            offset_of(kt_src, "Holder(x)") + TextSize::from(7),
            TextSize::from(1),
        );
        let field_arg = TextRange::at(
            offset_of(kt_src, "takeItem(box.field)") + TextSize::from(13),
            TextSize::from(5),
        );
        let fetch_arg = TextRange::at(
            offset_of(kt_src, "takeItem(box.fetch())") + TextSize::from(13),
            TextSize::from(5),
        );
        let local_arg = TextRange::at(
            offset_of(kt_src, "takeItem(localItem)") + TextSize::from(9),
            TextSize::from(9),
        );
        let local_explicit = nth_range(kt_src, "localItem", 2, 9);
        let local_implicit = nth_range(kt_src, "localItem", 3, 9);

        // Top-level call inside a top-level function has no enclosing class and no expected type.
        assert!(!contexts.contains_key(&top_note));
        // Kotlin constructor call argument records its parameter's expected class.
        assert_eq!(
            contexts.get(&ctor_arg),
            Some(&UsageContext {
                receiver: None,
                expected: Some(item_tid),
            })
        );
        assert_eq!(
            contexts.get(&field_arg),
            Some(&UsageContext {
                receiver: Some(box_tid),
                expected: Some(item_tid),
            })
        );
        assert_eq!(
            contexts.get(&fetch_arg),
            Some(&UsageContext {
                receiver: Some(box_tid),
                expected: Some(item_tid),
            })
        );
        assert_eq!(
            contexts.get(&local_arg),
            Some(&UsageContext {
                receiver: Some(service_tid),
                expected: Some(item_tid),
            })
        );
        assert_eq!(
            contexts.get(&local_explicit),
            Some(&UsageContext {
                receiver: Some(service_tid),
                expected: Some(item_tid),
            })
        );
        // Implicit local `val implicit = localItem` keeps its receiver but has no expected class.
        assert_eq!(
            contexts.get(&local_implicit),
            Some(&UsageContext {
                receiver: Some(service_tid),
                expected: None,
            })
        );
    }

    // Editing `Box.field` to return `Alt` updates `file_references_with_contexts` across files.
    let box_v2 = "package lib;\npublic class Box {\n    public Alt field;\n    public Item fetch() { return null; }\n}\n";
    db.set_file_text(box_file, box_v2);
    let kt_v2 = "package app\nimport lib.Alt\nimport lib.Box\nimport lib.Item\nclass KtService {\n    fun takeAlt(a: Alt) {}\n    fun useBox(box: Box) {\n        takeAlt(box.field)\n        val explicit: Alt = box.field\n    }\n}\n";
    db.set_file_text(kt_file, kt_v2);
    let box_tid = type_id_at(db.db(), box_file, box_v2, "Box {");
    let alt_tid = type_id_at(db.db(), alt_file, alt_src, "Alt {");
    let (refs_v2, contexts_v2) = file_references_with_contexts(db.db(), kt_file);
    assert!(refs_v2 == *file_references(db.db(), kt_file));

    let alt_field_arg = TextRange::at(
        offset_of(kt_v2, "takeAlt(box.field)") + TextSize::from(12),
        TextSize::from(5),
    );
    let alt_field_init = TextRange::at(
        offset_of(kt_v2, "explicit: Alt = box.field") + TextSize::from(20),
        TextSize::from(5),
    );
    assert_eq!(
        contexts_v2.get(&alt_field_arg),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(alt_tid),
        })
    );
    assert_eq!(
        contexts_v2.get(&alt_field_init),
        Some(&UsageContext {
            receiver: Some(box_tid),
            expected: Some(alt_tid),
        })
    );
}
