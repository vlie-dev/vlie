// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic ordering, serialization round-trips, trait invariants,
//! end-to-end sortedness, and `use_site` classification tests for
//! `vlie_analysis_references::references`.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis_references::references::{
    ReferenceKind, UsageContext, ValueNullness, file_references, use_site,
};
use vlie_analysis_symbols::spelling::UseSite;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};

const ALL_KINDS: [ReferenceKind; 6] = [
    ReferenceKind::Declaration,
    ReferenceKind::Read,
    ReferenceKind::Write,
    ReferenceKind::TypeRef,
    ReferenceKind::Import,
    ReferenceKind::Operator,
];

fn offset_of(source: &str, needle: &str) -> TextSize {
    let byte = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found in:\n{source}"));
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

fn full_root(db: &dyn Db, file: SourceFile) -> SyntaxNode {
    vlie_parse_queries::queries::full_cst(db, file).cst()
}

fn token_at(db: &dyn Db, file: SourceFile, offset: TextSize) -> SyntaxToken {
    let root = full_root(db, file);
    vlie_parse_queries::positioning::token_at_offset(&root, offset)
        .right_biased()
        .unwrap_or_else(|| panic!("no token at {offset:?}"))
}

fn assert_strictly_sorted_and_unique(refs: &[(TextRange, ReferenceKind)]) {
    assert!(!refs.is_empty());
    for pair in refs.windows(2) {
        let (r0, k0) = pair[0];
        let (r1, k1) = pair[1];
        assert!(
            (r0.start(), r0.end(), k0 as u8) < (r1.start(), r1.end(), k1 as u8),
            "references out of order or duplicated: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
}

fn canonical_slices(
    db: &dyn Db,
    file: SourceFile,
) -> (
    Vec<Vec<(TextRange, ReferenceKind)>>,
    FxHashSet<ReferenceKind>,
) {
    let index = file_references(db, file);
    let mut slices = Vec::new();
    let mut observed_kinds = FxHashSet::default();
    for (_symbol, refs) in index.iter() {
        assert_strictly_sorted_and_unique(refs);
        for &(_, kind) in refs {
            observed_kinds.insert(kind);
        }
        slices.push(refs.to_vec());
    }
    slices.sort_by(|a, b| {
        let key = |list: &[(TextRange, ReferenceKind)]| {
            list.iter()
                .map(|&(r, k)| (r.start(), r.end(), k as u8))
                .collect::<Vec<_>>()
        };
        key(a).cmp(&key(b))
    });
    (slices, observed_kinds)
}

#[test]
fn reference_entries_are_sorted_deterministically_by_range_and_kind() {
    let expected_discriminants: Vec<u8> = ALL_KINDS.iter().map(|&k| k as u8).collect();
    assert_eq!(expected_discriminants, vec![0, 1, 2, 3, 4, 5]);

    let java_src = "\
package lib.ord;
public class JavaHost {
    private int count;
    public int getCount() { return count; }
    public void setCount(int value) { this.count = value; }
}
";
    let kt_src = "\
package app.ord
import lib.ord.JavaHost
import app.ord.Vec
class Vec(var value: Int) {
    operator fun plus(other: Vec): Vec = Vec(value + other.value)
    operator fun invoke(scale: Int): Int = value * scale
}
fun exercise(host: JavaHost, other: app.ord.Vec, a: Vec): Int {
    val start = host.count
    host.count = start + 1
    host.count += 2
    host.count++
    val explicit = a.plus(other)
    val op = a + other
    val called = a(3)
    var total = start + explicit.value + op.value + called
    total += 1
    total++
    return total
}
";

    let mut db1 = TestDb::new();
    let (java_file_1, _) = db1.add_java(java_src);
    let (kt_file_1, _) = db1.add_kotlin(kt_src);
    db1.seal_workspace();

    let (kt_slices_1, kt_kinds_1) = canonical_slices(db1.db(), kt_file_1);
    let (java_slices_1, _) = canonical_slices(db1.db(), java_file_1);

    // Every ReferenceKind variant is exercised through `file_references`.
    assert_eq!(kt_kinds_1.len(), ALL_KINDS.len());
    for &kind in &ALL_KINDS {
        assert!(
            kt_kinds_1.contains(&kind),
            "missing {kind:?} in file_references"
        );
    }

    // Same-range multi-kind site: `a(3)` records both `Read` (receiver local) and `Operator` (`invoke`).
    let invoke_range = TextRange::at(offset_of(kt_src, "a(3)"), TextSize::from(1));
    let kinds_at_invoke: FxHashSet<ReferenceKind> = kt_slices_1
        .iter()
        .flat_map(|refs| refs.iter().copied())
        .filter(|&(r, _)| r == invoke_range)
        .map(|(_, k)| k)
        .collect();
    assert!(kinds_at_invoke.contains(&ReferenceKind::Read));
    assert!(kinds_at_invoke.contains(&ReferenceKind::Operator));

    // A second independent `TestDb` adding files in reverse order produces identical sorted slices.
    let mut db2 = TestDb::new();
    let (kt_file_2, _) = db2.add_kotlin(kt_src);
    let (java_file_2, _) = db2.add_java(java_src);
    db2.seal_workspace();

    let (kt_slices_2, kt_kinds_2) = canonical_slices(db2.db(), kt_file_2);
    let (java_slices_2, _) = canonical_slices(db2.db(), java_file_2);

    assert_eq!(kt_kinds_1, kt_kinds_2);
    assert_eq!(kt_slices_1, kt_slices_2);
    assert_eq!(java_slices_1, java_slices_2);
}

#[test]
fn reference_kind_serde_json_and_rkyv_round_trip_all_variants() {
    let mut json_strings = FxHashSet::default();
    let mut debug_strings = FxHashSet::default();
    let mut kind_set = FxHashSet::default();
    let mut kind_map = FxHashMap::default();

    for (idx, &kind) in ALL_KINDS.iter().enumerate() {
        let copied = kind;
        assert_eq!(copied, kind);
        assert!(kind_set.insert(kind));
        kind_map.insert(kind, idx);

        let dbg_str = format!("{kind:?}");
        assert!(!dbg_str.is_empty());
        assert!(debug_strings.insert(dbg_str));

        // JSON round-trip.
        let json = serde_json::to_string(&kind).expect("serialize ReferenceKind to JSON");
        assert!(json_strings.insert(json.clone()));
        let from_json: ReferenceKind =
            serde_json::from_str(&json).expect("deserialize ReferenceKind from JSON");
        assert_eq!(from_json, kind);

        // rkyv round-trip per variant.
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&kind)
            .expect("serialize ReferenceKind with rkyv");
        let from_rkyv = rkyv::from_bytes::<ReferenceKind, rkyv::rancor::Error>(&bytes)
            .expect("deserialize ReferenceKind with rkyv");
        assert_eq!(from_rkyv, kind);
    }

    assert_eq!(kind_set.len(), 6);
    assert_eq!(json_strings.len(), 6);
    assert_eq!(debug_strings.len(), 6);
    for (idx, &kind) in ALL_KINDS.iter().enumerate() {
        assert_eq!(kind_map.get(&kind), Some(&idx));
    }

    // Round-trip a vector of all variants together through both serde_json and rkyv.
    let all_vec = ALL_KINDS.to_vec();
    let json_vec = serde_json::to_string(&all_vec).expect("serialize vec to JSON");
    let restored_json: Vec<ReferenceKind> =
        serde_json::from_str(&json_vec).expect("deserialize vec from JSON");
    assert_eq!(restored_json, all_vec);

    let rkyv_vec =
        rkyv::to_bytes::<rkyv::rancor::Error>(&all_vec).expect("serialize vec with rkyv");
    let restored_rkyv = rkyv::from_bytes::<Vec<ReferenceKind>, rkyv::rancor::Error>(&rkyv_vec)
        .expect("deserialize vec with rkyv");
    assert_eq!(restored_rkyv, all_vec);

    // Unknown variant is rejected by serde_json.
    assert!(serde_json::from_str::<ReferenceKind>("\"NotAKind\"").is_err());
}

#[test]
fn usage_context_and_value_nullness_trait_invariants() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("package p;\nclass A {}\nclass B {}\n");
    db.seal_workspace();

    let a_tid = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("p", &["A"]),
    );
    let b_tid = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("p", &["B"]),
    );
    assert_ne!(a_tid, b_tid);

    let default_ctx = UsageContext::default();
    assert_eq!(
        default_ctx,
        UsageContext {
            receiver: None,
            expected: None,
        }
    );

    let combos = [
        default_ctx,
        UsageContext {
            receiver: Some(a_tid),
            expected: None,
        },
        UsageContext {
            receiver: None,
            expected: Some(a_tid),
        },
        UsageContext {
            receiver: Some(a_tid),
            expected: Some(b_tid),
        },
        UsageContext {
            receiver: Some(b_tid),
            expected: Some(a_tid),
        },
    ];
    let mut ctx_set = FxHashSet::default();
    let mut ctx_map = FxHashMap::default();
    for (i, &ctx) in combos.iter().enumerate() {
        let copy = ctx;
        assert_eq!(copy, ctx);
        assert!(!format!("{ctx:?}").is_empty());
        assert!(ctx_set.insert(ctx));
        ctx_map.insert(ctx, i);
    }
    assert_eq!(ctx_set.len(), combos.len());
    assert_eq!(ctx_map.get(&combos[3]), Some(&3));
    assert_eq!(ctx_map.get(&combos[4]), Some(&4));

    let nullness_variants = [ValueNullness::Nullable, ValueNullness::Platform];
    assert_ne!(nullness_variants[0], nullness_variants[1]);
    let mut null_set = FxHashSet::default();
    let mut null_map = FxHashMap::default();
    for (i, &variant) in nullness_variants.iter().enumerate() {
        let copy = variant;
        assert_eq!(copy, variant);
        assert!(!format!("{variant:?}").is_empty());
        assert!(null_set.insert(variant));
        null_map.insert(variant, i);
    }
    assert_eq!(null_set.len(), 2);
    assert_eq!(null_map.get(&ValueNullness::Nullable), Some(&0));
    assert_eq!(null_map.get(&ValueNullness::Platform), Some(&1));
}

#[test]
fn end_to_end_java_file_references_are_strictly_sorted_and_unique() {
    let lib_src = "\
package lib.core;
public @interface Mark { int level(); }
public class Item {
    public static int SHARED = 1;
    public int value;
    public Item(int v) { this.value = v; }
    public int bump(int delta) { return value + delta; }
}
";
    let user_src = "\
package app.work;
import lib.core.Item;
import lib.core.Mark;
import static lib.core.Item.SHARED;
/**
 * First doc {@link Item} and {@link Item#bump(int)} and {@link Item}.
 */
@Mark(level = SHARED)
public class Driver {
    Item cached = new Item(SHARED);
    /** Second doc {@link Item#value} and {@link Item}. */
    int run(Item input) {
        int acc = input.value;
        input.value = acc + SHARED;
        input.value++;
        acc += input.bump(cached.value);
        Item next = new Item(acc);
        return next.bump(input.bump(acc));
    }
}
";
    let mut db = TestDb::new();
    db.add_java(lib_src);
    let (user_file, _) = db.add_java(user_src);
    db.seal_workspace();

    let index = file_references(db.db(), user_file);
    assert!(index.iter().count() >= 6);
    assert!(index.documentation().count() >= 3);

    for (_symbol, refs) in index.iter() {
        assert_strictly_sorted_and_unique(refs);
    }
    for (_symbol, doc_ranges) in index.documentation() {
        assert!(!doc_ranges.is_empty());
        for pair in doc_ranges.windows(2) {
            assert!(
                pair[0].start() <= pair[1].start(),
                "documentation ranges not sorted: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    let symbols: Vec<_> = index.symbols().copied().collect();
    let unique: FxHashSet<_> = symbols.iter().copied().collect();
    assert_eq!(symbols.len(), unique.len());
}

#[test]
fn end_to_end_kotlin_file_references_are_strictly_sorted_and_unique() {
    let lib_src = "\
package lib.kt
annotation class Tag(val rank: Int)
class Num(var value: Int) {
    operator fun plus(other: Num): Num = Num(value + other.value)
    operator fun get(idx: Int): Int = value + idx
    operator fun invoke(scale: Int): Int = value * scale
}
typealias NumAlias = Num
fun topAdd(left: Int, right: Int): Int = left + right
";
    let user_src = "\
package app.kt
import lib.kt.Num
import lib.kt.NumAlias
import lib.kt.Tag
import lib.kt.topAdd
/**
 * Links [Num], [Num.value], [topAdd], and [Num].
 */
@Tag(rank = 2)
class Runner {
    /** Also mentions [Num] and [input]. */
    fun go(input: Num?, other: Num): String {
        var total = topAdd(right = other.value, left = other[1])
        val sum = other + other
        total += sum(3)
        total++
        val created = NumAlias(total)
        val first = \"$input\"
        val second = if (input != null) \"$input\" else \"$created\"
        return first + second
    }
}
";
    let mut db = TestDb::new();
    db.add_kotlin(lib_src);
    let (user_file, _) = db.add_kotlin(user_src);
    db.seal_workspace();

    let index = file_references(db.db(), user_file);
    assert!(index.iter().count() >= 10);
    assert!(index.documentation().count() >= 3);

    for (_symbol, refs) in index.iter() {
        assert_strictly_sorted_and_unique(refs);
    }
    for (_symbol, doc_ranges) in index.documentation() {
        assert!(!doc_ranges.is_empty());
        for pair in doc_ranges.windows(2) {
            assert!(
                pair[0].start() <= pair[1].start(),
                "KDoc ranges not sorted: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    let symbols: Vec<_> = index.symbols().copied().collect();
    let unique: FxHashSet<_> = symbols.iter().copied().collect();
    assert_eq!(symbols.len(), unique.len());
}

#[test]
fn use_site_classifies_java_kotlin_regular_property_and_property_callee() {
    let java_src = "\
package site;
public class Host {
    public int field;
    public Handler getCallback() { return null; }
    public int getLabel() { return 0; }
    public void ping() {}
    public static void statPing() {}
    void exercise(Host h) {
        int a = h.field;
        h.field = a;
        h.ping();
        Host.statPing();
    }
}
";
    let kt_src = "\
package site
import site.Host
class Handler {
    operator fun invoke(x: Int): Int = x
}
fun demo(h: Host, maybe: Host?, x: Int): Int {
    h.ping()
    val g = h.getCallback()
    val ref1 = Host::ping
    val ref2 = h::ping
    val p1 = h.label
    val p2 = h.callback
    val p3 = maybe?.label
    val localRead = x
    val directCall = h.callback(1)
    val safeCall = maybe?.callback(2)
    return localRead + directCall
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    // Every Java token site resolves to `UseSite::Java`.
    for needle in [
        "site;",
        "Host {",
        "h.field;",
        "h.field = a",
        "h.ping();",
        "Host.statPing();",
    ] {
        let base = offset_of(java_src, needle);
        let tok = token_at(db.db(), java_file, base);
        assert_eq!(
            use_site(db.db(), java_file, &tok),
            UseSite::Java,
            "{needle}"
        );
    }
    let j_member_tok = token_at(
        db.db(),
        java_file,
        offset_of(java_src, "h.ping();") + TextSize::from(2),
    );
    assert_eq!(use_site(db.db(), java_file, &j_member_tok), UseSite::Java);

    // Kotlin declarations, regular calls, direct getter calls, and callable refs -> `UseSite::Kotlin`.
    for (label, off) in [
        ("fun decl", offset_of(kt_src, "demo(")),
        (
            "regular call",
            offset_of(kt_src, "h.ping()") + TextSize::from(2),
        ),
        (
            "direct getter",
            offset_of(kt_src, "h.getCallback()") + TextSize::from(2),
        ),
        (
            "class callable ref",
            offset_of(kt_src, "Host::ping") + TextSize::from(6),
        ),
        (
            "bound callable ref",
            offset_of(kt_src, "h::ping") + TextSize::from(3),
        ),
    ] {
        let tok = token_at(db.db(), kt_file, off);
        assert_eq!(use_site(db.db(), kt_file, &tok), UseSite::Kotlin, "{label}");
    }

    // Kotlin property reads, safe-call property reads, and bare local reads -> `UseSite::KotlinProperty`.
    for (label, off) in [
        (
            "java prop read",
            offset_of(kt_src, "h.label") + TextSize::from(2),
        ),
        (
            "java callback read",
            offset_of(kt_src, "h.callback\n") + TextSize::from(2),
        ),
        (
            "safe prop read",
            offset_of(kt_src, "maybe?.label") + TextSize::from(7),
        ),
        (
            "bare local read",
            offset_of(kt_src, "localRead = x") + TextSize::from(12),
        ),
    ] {
        let tok = token_at(db.db(), kt_file, off);
        assert_eq!(
            use_site(db.db(), kt_file, &tok),
            UseSite::KotlinProperty,
            "{label}"
        );
    }

    // Kotlin property callees (both direct and safe-call) promote from `Kotlin` to `KotlinProperty`.
    let kindex = file_references(db.db(), kt_file);
    let direct_callee = token_at(
        db.db(),
        kt_file,
        offset_of(kt_src, "h.callback(1)") + TextSize::from(2),
    );
    assert!(kindex.is_property_callee(direct_callee.text_range()));
    assert_eq!(
        use_site(db.db(), kt_file, &direct_callee),
        UseSite::KotlinProperty
    );

    let safe_callee = token_at(
        db.db(),
        kt_file,
        offset_of(kt_src, "maybe?.callback(2)") + TextSize::from(7),
    );
    assert!(kindex.is_property_callee(safe_callee.text_range()));
    assert_eq!(
        use_site(db.db(), kt_file, &safe_callee),
        UseSite::KotlinProperty
    );

    // An ordinary Kotlin token outside a call or expression (e.g. type annotation) is `UseSite::Kotlin`.
    let type_tok = token_at(
        db.db(),
        kt_file,
        offset_of(kt_src, "h: Host") + TextSize::from(3),
    );
    assert_eq!(use_site(db.db(), kt_file, &type_tok), UseSite::Kotlin);
    assert!(!kindex.is_property_callee(type_tok.text_range()));
}

#[test]
fn file_references_clone_and_equality_semantics_across_languages() {
    let java_a = "class Same { int v; int get() { return v; } }\n";
    let java_b = "class Same { int v; int get() { return v + 1; } }\n";
    let kt_src = "class KSame { var v = 1; fun bump() { v++ } }\n";

    let mut db = TestDb::new();
    let (file_a, _) = db.add_java(java_a);
    let (file_b, _) = db.add_java(java_b);
    let (file_kt, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    {
        let refs_a = file_references(db.db(), file_a);
        let cloned_a = (*refs_a).clone();
        assert!(*refs_a == cloned_a);

        let refs_kt = file_references(db.db(), file_kt);
        assert!(*refs_a != *refs_kt);

        // Two distinct classes with identical structure differ in symbol identity.
        let refs_b = file_references(db.db(), file_b);
        assert!(*refs_a != *refs_b);
    }

    // Editing a file to keep identical references preserves its range list, while
    // adding a second read changes the index and keeps every slice strictly sorted.
    let before_count: usize = file_references(db.db(), file_a)
        .iter()
        .map(|(_, u)| u.len())
        .sum();
    db.set_file_text(file_a, java_b);
    let after_same_count: usize = file_references(db.db(), file_a)
        .iter()
        .map(|(_, u)| u.len())
        .sum();
    assert_eq!(before_count, after_same_count);

    db.set_file_text(
        file_a,
        "class Same { int v; int get() { return v + v; } }\n",
    );
    let refs_c = file_references(db.db(), file_a);
    let after_more_count: usize = refs_c.iter().map(|(_, u)| u.len()).sum();
    assert_eq!(after_more_count, before_count + 1);
    for (_, refs) in refs_c.iter() {
        assert_strictly_sorted_and_unique(refs);
    }
}
