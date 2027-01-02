// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `file_references` and `FileReferences` across Java and Kotlin.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis_references::references::{
    FileReferences, ReferenceKind, ValueNullness, file_references, use_site,
};
use vlie_analysis_symbols::navigation::symbol_at;
use vlie_analysis_symbols::spelling::UseSite;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{Db, SourceFile, TestDb, VlieDatabase};

const JAVA_LANG_STUBS: &str =
    "package java.lang;\npublic class Object {}\npublic final class String {}\n";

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
    TextRange::at(
        offset_of(source, needle),
        TextSize::try_from(len).expect("len"),
    )
}

fn nth_range(source: &str, needle: &str, n: usize, len: usize) -> TextRange {
    TextRange::at(
        nth_offset(source, needle, n),
        TextSize::try_from(len).expect("len"),
    )
}

fn token_at_offset(db: &dyn Db, file: SourceFile, offset: TextSize) -> SyntaxToken {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    vlie_parse_queries::positioning::token_at_offset(&root, offset)
        .right_biased()
        .unwrap_or_else(|| panic!("no token at {offset:?}"))
}

fn sym_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    source: &str,
    needle: &str,
) -> DefKind<'db> {
    symbol_at(db, file, offset_of(source, needle))
        .unwrap_or_else(|| panic!("no symbol at {needle:?} in:\n{source}"))
}

fn text_kinds<'a>(
    source: &'a str,
    refs: &[(TextRange, ReferenceKind)],
) -> Vec<(&'a str, ReferenceKind)> {
    refs.iter().map(|&(r, k)| (&source[r], k)).collect()
}

fn range_texts<'a>(source: &'a str, ranges: &[TextRange]) -> Vec<&'a str> {
    ranges.iter().map(|&r| &source[r]).collect()
}

#[test]
fn shared_index_resolves_javadoc_references_to_declarations() {
    let target_src = "package demo;\npublic class Target {\n    public int value;\n    public void work(int n) {}\n}\n";
    let doc_only_src = "package demo;\npublic class DocOnly {}\n";
    let holder_src = "\
package demo;
/** Uses {@link Target}, {@link Target#work(int)}, {@link Target#value}, and {@link DocOnly}. */
public class Holder {
    void run(Target t) { t.work(t.value); }
}
";
    let mut db = TestDb::new();
    let (target_file, _) = db.add_java(target_src);
    let (doc_only_file, _) = db.add_java(doc_only_src);
    let (holder_file, _) = db.add_java(holder_src);
    db.seal_workspace();

    let target_sym = sym_at(db.db(), target_file, target_src, "Target {");
    let value_sym = sym_at(db.db(), target_file, target_src, "value;");
    let work_sym = sym_at(db.db(), target_file, target_src, "work(int");
    let doc_only_sym = sym_at(db.db(), doc_only_file, doc_only_src, "DocOnly {");

    let index = file_references(db.db(), holder_file);
    assert_eq!(
        range_texts(holder_src, index.documentation_of(&target_sym)),
        vec!["Target"]
    );
    assert_eq!(
        range_texts(holder_src, index.documentation_of(&work_sym)),
        vec!["Target#work(int)"]
    );
    assert_eq!(
        range_texts(holder_src, index.documentation_of(&value_sym)),
        vec!["Target#value"]
    );
    assert_eq!(
        range_texts(holder_src, index.documentation_of(&doc_only_sym)),
        vec!["DocOnly"]
    );

    assert!(index.of(&doc_only_sym).is_empty());
    assert!(index.mentions(&doc_only_sym));
    assert!(index.mentions(&target_sym));
    assert_eq!(
        text_kinds(holder_src, index.of(&target_sym)),
        vec![("Target", ReferenceKind::TypeRef)]
    );
    assert_eq!(
        text_kinds(holder_src, index.of(&work_sym)),
        vec![("work", ReferenceKind::Read)]
    );
    assert_eq!(
        text_kinds(holder_src, index.of(&value_sym)),
        vec![("value", ReferenceKind::Read)]
    );

    let all_symbols: Vec<DefKind<'_>> = index.symbols().copied().collect();
    assert_eq!(all_symbols.iter().filter(|&&s| s == target_sym).count(), 1);
    assert_eq!(
        all_symbols.iter().filter(|&&s| s == doc_only_sym).count(),
        1
    );
    let doc_map: FxHashMap<DefKind<'_>, Vec<TextRange>> = index
        .documentation()
        .map(|(&s, rs)| (s, rs.to_vec()))
        .collect();
    assert_eq!(
        doc_map.get(&target_sym).map(Vec::as_slice),
        Some(index.documentation_of(&target_sym))
    );
    assert_eq!(
        doc_map.get(&doc_only_sym).map(Vec::as_slice),
        Some(index.documentation_of(&doc_only_sym))
    );
}

#[test]
fn shared_index_resolves_markdown_javadoc_references_to_declarations() {
    let text = concat!(
        "interface Holder {\n",
        "    void member(int a);\n",
        "    /** {@link Holder#member(int)} {@link Missing} */\n",
        "    void documented();\n",
        "    /// [#member]\n",
        "    /// [Holder#member(int)]\n",
        "    void markdown();\n}",
    );
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    let member = sym_at(db, file, text, "member(int a)");
    assert!(index.of(&member).is_empty());
    assert_eq!(
        range_texts(text, index.documentation_of(&member)),
        vec!["Holder#member(int)", "#member", "Holder#member(int)"]
    );
}

#[test]
fn a_module_directive_references_the_types_it_names() {
    let spi_src = "package p;\npublic interface Spi {}\n";
    let impl_a_src = "package q;\npublic class ImplA implements p.Spi {}\n";
    let impl_b_src = "package q;\npublic class ImplB implements p.Spi {}\n";
    let opened_src = "package r;\npublic class Opened {}\n";
    let module_src = "\
module app {
    exports p;
    opens r;
    uses p.Spi;
    provides p.Spi with q.ImplA, q.ImplB;
}
";
    let mut db = TestDb::new();
    let (spi_file, _) = db.add_file_at("src/p/Spi.java", spi_src, Language::Java);
    let (impl_a_file, _) = db.add_file_at("src/q/ImplA.java", impl_a_src, Language::Java);
    let (impl_b_file, _) = db.add_file_at("src/q/ImplB.java", impl_b_src, Language::Java);
    let (opened_file, _) = db.add_file_at("src/r/Opened.java", opened_src, Language::Java);
    let (mod_file, _) = db.add_file_at("src/module-info.java", module_src, Language::Java);
    db.seal_workspace();

    let spi = sym_at(db.db(), spi_file, spi_src, "Spi {");
    let impl_a = sym_at(db.db(), impl_a_file, impl_a_src, "ImplA ");
    let impl_b = sym_at(db.db(), impl_b_file, impl_b_src, "ImplB ");
    let pkg_p = sym_at(db.db(), spi_file, spi_src, "p;");
    let pkg_q = sym_at(db.db(), impl_a_file, impl_a_src, "q;");
    let pkg_r = sym_at(db.db(), opened_file, opened_src, "r;");

    let index = file_references(db.db(), mod_file);
    assert_eq!(
        index.of(&spi),
        &[
            (nth_range(module_src, "Spi", 0, 3), ReferenceKind::TypeRef),
            (nth_range(module_src, "Spi", 1, 3), ReferenceKind::TypeRef),
        ]
    );
    assert_eq!(
        index.of(&impl_a),
        &[(range_at(module_src, "ImplA", 5), ReferenceKind::TypeRef)]
    );
    assert_eq!(
        index.of(&impl_b),
        &[(range_at(module_src, "ImplB", 5), ReferenceKind::TypeRef)]
    );
    assert_eq!(
        index.of(&pkg_p),
        &[
            (range_at(module_src, "p.Spi;", 1), ReferenceKind::TypeRef),
            (
                range_at(module_src, "p.Spi with", 1),
                ReferenceKind::TypeRef
            ),
        ]
    );
    assert_eq!(
        index.of(&pkg_q),
        &[
            (range_at(module_src, "q.ImplA", 1), ReferenceKind::TypeRef),
            (range_at(module_src, "q.ImplB", 1), ReferenceKind::TypeRef),
        ]
    );
    assert!(!index.mentions(&pkg_r));
}

#[test]
fn an_import_references_the_statics_its_class_inherits() {
    let base_src = "package p;\npublic class Base {\n    public static final int TAG = 7;\n    public static void helper() {}\n    public static void helper(int x) {}\n}\n";
    let sub_src = "package p;\npublic class Sub extends Base {}\n";
    let use_src =
        "package q;\nimport static p.Sub.TAG;\nimport static p.Sub.helper;\nclass Use {}\n";
    let mut db = TestDb::new();
    let (base_file, _) = db.add_java(base_src);
    let (sub_file, _) = db.add_java(sub_src);
    let (use_file, _) = db.add_java(use_src);
    db.seal_workspace();

    let tag = sym_at(db.db(), base_file, base_src, "TAG =");
    let helper0 = sym_at(db.db(), base_file, base_src, "helper()");
    let helper1 = sym_at(db.db(), base_file, base_src, "helper(int");
    let sub = sym_at(db.db(), sub_file, sub_src, "Sub ");
    let pkg_p = sym_at(db.db(), base_file, base_src, "p;");

    assert!(helper0 != helper1);
    let index = file_references(db.db(), use_file);
    assert_eq!(
        index.of(&tag),
        &[(range_at(use_src, "TAG;", 3), ReferenceKind::Import)]
    );
    assert_eq!(
        index.of(&helper0),
        &[(range_at(use_src, "helper;", 6), ReferenceKind::Import)]
    );
    assert_eq!(
        index.of(&helper1),
        &[(range_at(use_src, "helper;", 6), ReferenceKind::Import)]
    );
    assert_eq!(
        index.of(&sub),
        &[
            (range_at(use_src, "Sub.TAG", 3), ReferenceKind::Import),
            (range_at(use_src, "Sub.helper", 3), ReferenceKind::Import),
        ]
    );
    assert_eq!(
        index.of(&pkg_p),
        &[
            (range_at(use_src, "p.Sub.TAG", 1), ReferenceKind::Import),
            (range_at(use_src, "p.Sub.helper", 1), ReferenceKind::Import),
        ]
    );
}

#[test]
fn an_import_from_a_class_references_none_of_its_instance_members() {
    let java_base_src = "package p;\npublic class Base { public int instField; public void instMethod() {} public static void statMethod() {} }\n";
    let java_use_src = "package q;\nimport static p.Base.instField;\nimport static p.Base.instMethod;\nimport p.Base.statMethod;\nclass Use {}\n";
    let kt_holder_src = "package k\nclass Holder { val instProp = 1; fun instFun() {} }\nobject Singleton { val objProp = 2; fun objFun() {} }\n";
    let kt_use_src = "package m\nimport k.Holder.instProp\nimport k.Holder.instFun\nimport k.Singleton.objProp\nimport k.Singleton.objFun\nfun touch() {}\n";
    let mut db = TestDb::new();
    let (jbase_file, _) = db.add_java(java_base_src);
    let (juse_file, _) = db.add_java(java_use_src);
    let (kholder_file, _) = db.add_kotlin(kt_holder_src);
    let (kuse_file, _) = db.add_kotlin(kt_use_src);
    db.seal_workspace();

    let jindex = file_references(db.db(), juse_file);
    assert!(!jindex.mentions(&sym_at(db.db(), jbase_file, java_base_src, "instField;")));
    assert!(!jindex.mentions(&sym_at(db.db(), jbase_file, java_base_src, "instMethod()")));
    assert!(!jindex.mentions(&sym_at(db.db(), jbase_file, java_base_src, "statMethod()")));

    let kindex = file_references(db.db(), kuse_file);
    assert!(!kindex.mentions(&sym_at(db.db(), kholder_file, kt_holder_src, "instProp =")));
    assert!(!kindex.mentions(&sym_at(db.db(), kholder_file, kt_holder_src, "instFun()")));
    let kt_obj_prop = sym_at(db.db(), kholder_file, kt_holder_src, "objProp =");
    let kt_obj_fun = sym_at(db.db(), kholder_file, kt_holder_src, "objFun()");
    assert_eq!(
        kindex.of(&kt_obj_prop),
        &[(range_at(kt_use_src, "objProp", 7), ReferenceKind::Import)]
    );
    assert_eq!(
        kindex.of(&kt_obj_fun),
        &[(range_at(kt_use_src, "objFun", 6), ReferenceKind::Import)]
    );
}

#[test]
fn the_keyword_of_a_constructor_invocation_is_no_use_of_a_name() {
    let java_src = "\
class Base { Base(int n) {} Base() {} }
class Sub extends Base {
    Sub(int n) { super(n); }
    Sub() { this(1); }
    static Sub make() { return new Sub(2); }
}
";
    let kt_src = "\
open class KBase(n: Int) { constructor() : this(1) }
class KSub : KBase {
    constructor(n: Int) : super(n)
    constructor() : this(3)
}
fun build(): KSub = KSub(4)
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let base_ctor = sym_at(db.db(), java_file, java_src, "Base(int");
    let sub_ctor = sym_at(db.db(), java_file, java_src, "Sub(int");
    let jindex = file_references(db.db(), java_file);
    assert!(jindex.of(&base_ctor).is_empty());
    assert_eq!(
        jindex.of(&sub_ctor),
        &[(range_at(java_src, "Sub(2)", 3), ReferenceKind::Read)]
    );
    let super_kw = range_at(java_src, "super(n)", 5);
    let this_kw = range_at(java_src, "this(1)", 4);
    for (_, refs) in jindex.iter() {
        assert!(!refs.iter().any(|&(r, _)| r == super_kw || r == this_kw));
    }

    let kindex = file_references(db.db(), kt_file);
    let k_super_kw = range_at(kt_src, "super(n)", 5);
    let k_this_0 = range_at(kt_src, "this(1)", 4);
    let k_this_1 = range_at(kt_src, "this(3)", 4);
    for (_, refs) in kindex.iter() {
        assert!(
            !refs
                .iter()
                .any(|&(r, _)| r == k_super_kw || r == k_this_0 || r == k_this_1)
        );
    }
    let ksub_ctor = sym_at(db.db(), kt_file, kt_src, "KSub(4)");
    assert!(matches!(ksub_ctor, DefKind::Constructor(_)));
    assert_eq!(
        kindex.of(&ksub_ctor),
        &[(range_at(kt_src, "KSub(4)", 4), ReferenceKind::Read)]
    );
}

#[test]
fn file_references_api_distinguishes_code_doc_both_and_absent_symbols() {
    let empty = FileReferences::default();
    assert_eq!(empty.symbols().count(), 0);
    assert_eq!(empty.iter().count(), 0);
    assert_eq!(empty.documentation().count(), 0);
    assert_eq!(empty.smart_casts().count(), 0);
    assert_eq!(empty.nullness().count(), 0);
    assert!(!empty.is_property_callee(TextRange::new(0.into(), 1.into())));

    let defs_src = "package api;\npublic class CodeOnly {}\npublic class DocOnly {}\npublic class Both {}\npublic class Absent {}\n";
    let user_src = "package api;\n/** Mentions {@link DocOnly} and {@link Both}. */\npublic class User { CodeOnly a; Both b; }\n";
    let mut db = TestDb::new();
    let (defs_file, _) = db.add_java(defs_src);
    let (user_file, _) = db.add_java(user_src);
    db.seal_workspace();

    let code_only = sym_at(db.db(), defs_file, defs_src, "CodeOnly");
    let doc_only = sym_at(db.db(), defs_file, defs_src, "DocOnly");
    let both = sym_at(db.db(), defs_file, defs_src, "Both");
    let absent = sym_at(db.db(), defs_file, defs_src, "Absent");

    let index = file_references(db.db(), user_file);
    assert!(
        !index.of(&code_only).is_empty()
            && index.documentation_of(&code_only).is_empty()
            && index.mentions(&code_only)
    );
    assert!(
        index.of(&doc_only).is_empty()
            && index.documentation_of(&doc_only).len() == 1
            && index.mentions(&doc_only)
    );
    assert!(
        index.of(&both).len() == 1
            && index.documentation_of(&both).len() == 1
            && index.mentions(&both)
    );
    assert!(
        index.of(&absent).is_empty()
            && index.documentation_of(&absent).is_empty()
            && !index.mentions(&absent)
    );

    let code_keys: FxHashSet<DefKind<'_>> = index.iter().map(|(&s, _)| s).collect();
    assert!(code_keys.contains(&code_only) && code_keys.contains(&both));
    assert!(!code_keys.contains(&doc_only) && !code_keys.contains(&absent));

    let symbol_list: Vec<DefKind<'_>> = index.symbols().copied().collect();
    let symbol_set: FxHashSet<DefKind<'_>> = symbol_list.iter().copied().collect();
    assert_eq!(symbol_list.len(), symbol_set.len());
    assert!(
        symbol_set.contains(&code_only)
            && symbol_set.contains(&doc_only)
            && symbol_set.contains(&both)
    );
    assert!(!symbol_set.contains(&absent));
}

#[test]
fn java_and_kotlin_access_classification_separates_reads_from_writes() {
    let java_src = "\
class Box {
    int count;
    void mutate(Box other, boolean flag) {
        int local = 1;
        local = 2; local += 3; ++local; local--;
        int neg = -local; boolean inv = !flag;
        this.count = other.count; other.count++; --this.count;
    }
}
";
    let kt_src = "\
class KBox {
    var count: Int = 0
    fun mutate(other: KBox, flag: Boolean) {
        var local = 1
        local = 2; local += 3; ++local; local--
        val neg = -local; val inv = !flag
        other.count = this.count; other.count++; --other.count
    }
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let jindex = file_references(db.db(), java_file);
    let expected_local = vec![
        ("local", ReferenceKind::Write),
        ("local", ReferenceKind::Write),
        ("local", ReferenceKind::Write),
        ("local", ReferenceKind::Write),
        ("local", ReferenceKind::Read),
    ];
    let expected_count = vec![
        ("count", ReferenceKind::Write),
        ("count", ReferenceKind::Read),
        ("count", ReferenceKind::Write),
        ("count", ReferenceKind::Write),
    ];
    assert_eq!(
        text_kinds(
            java_src,
            jindex.of(&sym_at(db.db(), java_file, java_src, "local = 1"))
        ),
        expected_local
    );
    assert_eq!(
        text_kinds(
            java_src,
            jindex.of(&sym_at(db.db(), java_file, java_src, "flag)"))
        ),
        vec![("flag", ReferenceKind::Read)]
    );
    assert_eq!(
        text_kinds(
            java_src,
            jindex.of(&sym_at(db.db(), java_file, java_src, "count;"))
        ),
        expected_count
    );
    assert_eq!(
        text_kinds(
            java_src,
            jindex.of(&sym_at(db.db(), java_file, java_src, "other,"))
        ),
        vec![
            ("other", ReferenceKind::Read),
            ("other", ReferenceKind::Read)
        ]
    );

    let kindex = file_references(db.db(), kt_file);
    assert_eq!(
        text_kinds(
            kt_src,
            kindex.of(&sym_at(db.db(), kt_file, kt_src, "local = 1"))
        ),
        expected_local
    );
    assert_eq!(
        text_kinds(
            kt_src,
            kindex.of(&sym_at(db.db(), kt_file, kt_src, "flag: Boolean"))
        ),
        vec![("flag", ReferenceKind::Read)]
    );
    assert_eq!(
        text_kinds(
            kt_src,
            kindex.of(&sym_at(db.db(), kt_file, kt_src, "count: Int"))
        ),
        expected_count
    );
    assert_eq!(
        text_kinds(
            kt_src,
            kindex.of(&sym_at(db.db(), kt_file, kt_src, "other: KBox"))
        ),
        vec![
            ("other", ReferenceKind::Read),
            ("other", ReferenceKind::Read),
            ("other", ReferenceKind::Read)
        ]
    );
}

#[test]
fn kotlin_operators_and_convention_sites_record_operator_references() {
    let kt_src = "\
class Vec {
    operator fun plus(other: Vec): Vec = this
    operator fun unaryMinus(): Vec = this
    operator fun get(i: Int): Int = i
    operator fun set(i: Int, v: Int) {}
    operator fun invoke(x: Int): Int = x
}
class Iter { operator fun hasNext(): Boolean = false; operator fun next(): Int = 0 }
class Seq { operator fun iterator(): Iter = Iter() }
class PairBox { operator fun component1(): Int = 1; operator fun component2(): Int = 2 }
class Delegate {
    operator fun getValue(thisRef: Any?, prop: Any?): Int = 1
    operator fun setValue(thisRef: Any?, prop: Any?, value: Int) {}
}
class Host { var delegated: Int by Delegate() }
fun exercise(a: Vec, b: Vec, seq: Seq, pair: PairBox): Int {
    val sum = a + b; val neg = -a; val elem = a[0]; a[1] = 9; val called = a(42)
    for (item in seq) {}
    val (first, second) = pair
    return elem + called + first + second
}
";
    let (mut db, file) = TestDb::single_kotlin(kt_src);
    db.seal_workspace();

    let index = file_references(db.db(), file);
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "plus(")),
        &[(range_at(kt_src, "+ b", 1), ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "unaryMinus(")),
        &[(range_at(kt_src, "-a", 1), ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "get(i:")),
        &[(range_at(kt_src, "[0]", 1), ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "set(i:")),
        &[(range_at(kt_src, "[1]", 1), ReferenceKind::Operator)]
    );

    let invoke_range = range_at(kt_src, "a(42)", 1);
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "invoke(x:")),
        &[(invoke_range, ReferenceKind::Operator)]
    );
    assert!(
        index
            .of(&sym_at(db.db(), file, kt_src, "a: Vec"))
            .contains(&(invoke_range, ReferenceKind::Read))
    );

    let seq_range = range_at(kt_src, "seq)", 3);
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "iterator()")),
        &[(seq_range, ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "hasNext()")),
        &[(seq_range, ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "next()")),
        &[(seq_range, ReferenceKind::Operator)]
    );

    assert_eq!(
        text_kinds(
            kt_src,
            index.of(&sym_at(db.db(), file, kt_src, "component1()"))
        ),
        vec![("first", ReferenceKind::Operator)]
    );
    assert_eq!(
        text_kinds(
            kt_src,
            index.of(&sym_at(db.db(), file, kt_src, "component2()"))
        ),
        vec![("second", ReferenceKind::Operator)]
    );

    let by_range = range_at(kt_src, "by Delegate", 2);
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "getValue(")),
        &[(by_range, ReferenceKind::Operator)]
    );
    assert_eq!(
        index.of(&sym_at(db.db(), file, kt_src, "setValue(")),
        &[(by_range, ReferenceKind::Operator)]
    );
}

#[test]
fn java_and_kotlin_annotations_and_named_argument_labels() {
    let java_ann_src = "\
package ann;
public @interface JTag { int count(); String label() default \"\"; }
public class Consts { public static final int LIMIT = 9; }
";
    let java_use_src = "package app;\nimport ann.Consts;\n@ann.JTag(count = Consts.LIMIT, label = \"ok\")\npublic class Annotated {}\n";
    let kt_src = "\
package app
annotation class KTag(val weight: Int)
class PairBox(val left: Int, right: Int) { val combined = right }
fun compute(alpha: Int, beta: Int): Int = alpha + beta
@KTag(weight = 3)
@ann.JTag(count = 5)
class KtUser {
    fun run(): PairBox {
        val total = compute(beta = 2, alpha = 1)
        return PairBox(right = total, left = 4)
    }
}
";
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (jann_file, _) = db.add_java(java_ann_src);
    let (juse_file, _) = db.add_java(java_use_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let pkg_ann = sym_at(db.db(), jann_file, java_ann_src, "ann;");
    let jtag = sym_at(db.db(), jann_file, java_ann_src, "JTag {");
    let jtag_count = sym_at(db.db(), jann_file, java_ann_src, "count();");
    let jtag_label = sym_at(db.db(), jann_file, java_ann_src, "label()");
    let const_limit = sym_at(db.db(), jann_file, java_ann_src, "LIMIT =");

    let jindex = file_references(db.db(), juse_file);
    assert!(jindex.of(&pkg_ann).contains(&(
        range_at(java_use_src, "ann.JTag", 3),
        ReferenceKind::TypeRef
    )));
    assert_eq!(
        jindex.of(&jtag),
        &[(range_at(java_use_src, "JTag(", 4), ReferenceKind::TypeRef)]
    );
    assert_eq!(
        jindex.of(&jtag_count),
        &[(range_at(java_use_src, "count =", 5), ReferenceKind::Read)]
    );
    assert_eq!(
        jindex.of(&jtag_label),
        &[(range_at(java_use_src, "label =", 5), ReferenceKind::Read)]
    );
    assert_eq!(
        jindex.of(&const_limit),
        &[(range_at(java_use_src, "LIMIT,", 5), ReferenceKind::Read)]
    );

    let kindex = file_references(db.db(), kt_file);
    assert_eq!(
        kindex.of(&sym_at(db.db(), kt_file, kt_src, "KTag(")),
        &[(range_at(kt_src, "KTag(weight", 4), ReferenceKind::TypeRef)]
    );
    assert_eq!(
        kindex.of(&sym_at(db.db(), kt_file, kt_src, "weight: Int")),
        &[(range_at(kt_src, "weight = 3", 6), ReferenceKind::Read)]
    );
    assert_eq!(
        kindex.of(&jtag),
        &[(range_at(kt_src, "JTag(count", 4), ReferenceKind::TypeRef)]
    );
    assert_eq!(
        kindex.of(&jtag_count),
        &[(range_at(kt_src, "count = 5", 5), ReferenceKind::Read)]
    );
    assert!(
        kindex
            .of(&sym_at(db.db(), kt_file, kt_src, "alpha: Int"))
            .contains(&(range_at(kt_src, "alpha = 1", 5), ReferenceKind::Read))
    );
    assert!(
        kindex
            .of(&sym_at(db.db(), kt_file, kt_src, "beta: Int"))
            .contains(&(range_at(kt_src, "beta = 2", 4), ReferenceKind::Read))
    );
    assert_eq!(
        kindex.of(&sym_at(db.db(), kt_file, kt_src, "left: Int")),
        &[(range_at(kt_src, "left = 4", 4), ReferenceKind::Read)]
    );
    assert!(
        kindex
            .of(&sym_at(db.db(), kt_file, kt_src, "right: Int"))
            .contains(&(range_at(kt_src, "right = total", 5), ReferenceKind::Read))
    );
}

#[test]
fn kotlin_string_templates_and_expression_typealias_references() {
    let kt_src = "\
class Box
typealias BoxAlias = Box
fun render(plain: Box, maybe: Box?): String {
    val s1 = \"$plain\"
    val s2 = \"$maybe\"
    val s3 = if (maybe != null) \"$maybe\" else \"\"
    val built = BoxAlias()
    val ref = BoxAlias::class
    val typed: BoxAlias = built
    return s1 + s2 + s3
}
";
    let (mut db, file) = TestDb::single_kotlin(kt_src);
    db.seal_workspace();

    let plain_sym = sym_at(db.db(), file, kt_src, "plain: Box");
    let maybe_sym = sym_at(db.db(), file, kt_src, "maybe: Box?");
    let alias_sym = sym_at(db.db(), file, kt_src, "BoxAlias =");
    assert!(matches!(alias_sym, DefKind::TypeAlias(_)));

    let index = file_references(db.db(), file);
    let plain_tpl = TextRange::at(
        offset_of(kt_src, "$plain") + TextSize::from(1),
        TextSize::from(5),
    );
    let maybe_tpl_raw = TextRange::at(
        nth_offset(kt_src, "$maybe", 0) + TextSize::from(1),
        TextSize::from(5),
    );
    let maybe_tpl_cast = TextRange::at(
        nth_offset(kt_src, "$maybe", 1) + TextSize::from(1),
        TextSize::from(5),
    );

    assert_eq!(index.of(&plain_sym), &[(plain_tpl, ReferenceKind::Read)]);
    assert!(
        index
            .of(&maybe_sym)
            .contains(&(maybe_tpl_raw, ReferenceKind::Read))
    );
    assert!(
        index
            .of(&maybe_sym)
            .contains(&(maybe_tpl_cast, ReferenceKind::Read))
    );

    let casts: FxHashSet<TextRange> = index.smart_casts().collect();
    assert!(
        !casts.contains(&plain_tpl)
            && !casts.contains(&maybe_tpl_raw)
            && casts.contains(&maybe_tpl_cast)
    );

    let nullness: FxHashMap<TextRange, ValueNullness> = index.nullness().collect();
    assert!(!nullness.contains_key(&plain_tpl));
    assert_eq!(nullness.get(&maybe_tpl_raw), Some(&ValueNullness::Nullable));
    assert!(!nullness.contains_key(&maybe_tpl_cast));

    assert_eq!(
        index.of(&alias_sym),
        &[
            (range_at(kt_src, "BoxAlias()", 8), ReferenceKind::TypeRef),
            (
                range_at(kt_src, "BoxAlias::class", 8),
                ReferenceKind::TypeRef
            ),
            (
                range_at(kt_src, "BoxAlias = built", 8),
                ReferenceKind::TypeRef
            ),
        ]
    );
}

#[test]
fn kotlin_smart_casts_and_value_nullness_across_java_interop() {
    let java_src = "\
package interop;
public class JItem { public int id() { return 1; } }
public class JBox { public JItem field; public JItem fetch() { return field; } }
";
    let kt_src = "\
package interop
open class Base
class Sub : Base() { fun subPing(): Int = 1 }
class Callable { operator fun invoke(): Sub? = null }
fun maybeSub(): Sub? = null
fun withBase(f: (Base) -> Int): Int = 0
fun withNullable(f: (Sub?) -> Int): Int = 0
fun inspect(jbox: JBox, item: Sub?, base: Base, definite: Sub, callVal: Callable): Int {
    val r1 = item
    val r2 = maybeSub()
    val r3 = definite
    val r4 = Sub()
    val p1 = jbox.field
    val p2 = jbox.fetch()
    val v1 = callVal()
    val a = if (item != null) item.subPing() else 0
    val b = if (base is Sub) base.subPing() else 0
    val c = withBase { if (it is Sub) it.subPing() else 0 }
    val d = withNullable { if (it != null) it.subPing() else 0 }
    return a + b + c + d
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    // Java files record no nullness entries.
    assert_eq!(file_references(db.db(), java_file).nullness().count(), 0);

    let index = file_references(db.db(), kt_file);
    let casts: FxHashSet<TextRange> = index.smart_casts().collect();
    assert!(!casts.contains(&range_at(kt_src, "item != null", 4)));
    assert!(casts.contains(&range_at(kt_src, "item.subPing", 4)));
    assert!(!casts.contains(&range_at(kt_src, "base is Sub", 4)));
    assert!(casts.contains(&range_at(kt_src, "base.subPing", 4)));
    assert!(!casts.contains(&range_at(kt_src, "it is Sub", 2)));
    assert!(casts.contains(&nth_range(kt_src, "it.subPing", 0, 2)));
    assert!(!casts.contains(&range_at(kt_src, "it != null", 2)));
    assert!(casts.contains(&nth_range(kt_src, "it.subPing", 1, 2)));

    let nullness: FxHashMap<TextRange, ValueNullness> = index.nullness().collect();
    assert_eq!(
        nullness.get(&TextRange::at(
            offset_of(kt_src, "= item\n") + TextSize::from(2),
            TextSize::from(4)
        )),
        Some(&ValueNullness::Nullable)
    );
    assert_eq!(
        nullness.get(&range_at(kt_src, "maybeSub()\n", 8)),
        Some(&ValueNullness::Nullable)
    );
    assert_eq!(
        nullness.get(&TextRange::at(
            offset_of(kt_src, "jbox.field") + TextSize::from(5),
            TextSize::from(5)
        )),
        Some(&ValueNullness::Platform)
    );
    assert_eq!(
        nullness.get(&TextRange::at(
            offset_of(kt_src, "jbox.fetch()") + TextSize::from(5),
            TextSize::from(5)
        )),
        Some(&ValueNullness::Platform)
    );
    // Non-null reads, constructors, smart-casted reads, and value callees are omitted.
    assert!(!nullness.contains_key(&TextRange::at(
        offset_of(kt_src, "= definite") + TextSize::from(2),
        TextSize::from(8)
    )));
    assert!(!nullness.contains_key(&range_at(kt_src, "Sub()\n", 3)));
    assert!(!nullness.contains_key(&range_at(kt_src, "item.subPing", 4)));
    assert!(!nullness.contains_key(&range_at(kt_src, "callVal()", 7)));
}

#[test]
fn kotlin_kdoc_and_java_anonymous_class_doc_targets_resolve_locals_and_symbols() {
    let kt_src = "\
package docs
class Target { fun ping(): Int = 1 }
fun topHelper(): Int = 2
/** Uses [input], [Target], [Target.ping], and [topHelper]. */
fun documented(input: Target): Int = input.ping()
";
    let java_src = "\
package docs;
interface Runner { void run(); }
public class AnonHost {
    void start() {
        Runner r = new Runner() {
            /** Delegates to {@link #helper()}. */
            public void run() { helper(); }
            void helper() {}
        };
    }
}
";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();

    let kt_input = sym_at(db.db(), kt_file, kt_src, "input: Target");
    assert!(matches!(kt_input, DefKind::Local { .. }));
    let kindex = file_references(db.db(), kt_file);
    assert_eq!(
        range_texts(kt_src, kindex.documentation_of(&kt_input)),
        vec!["input"]
    );
    assert_eq!(
        range_texts(
            kt_src,
            kindex.documentation_of(&sym_at(db.db(), kt_file, kt_src, "Target {"))
        ),
        vec!["Target"]
    );
    assert_eq!(
        range_texts(
            kt_src,
            kindex.documentation_of(&sym_at(db.db(), kt_file, kt_src, "ping():"))
        ),
        vec!["Target.ping"]
    );
    assert_eq!(
        range_texts(
            kt_src,
            kindex.documentation_of(&sym_at(db.db(), kt_file, kt_src, "topHelper():"))
        ),
        vec!["topHelper"]
    );

    let anon_helper = sym_at(db.db(), java_file, java_src, "helper() {}");
    let jindex = file_references(db.db(), java_file);
    assert_eq!(
        range_texts(java_src, jindex.documentation_of(&anon_helper)),
        vec!["#helper()"]
    );
    assert_eq!(
        text_kinds(java_src, jindex.of(&anon_helper)),
        vec![("helper", ReferenceKind::Read)]
    );
}

#[test]
fn package_declarations_imports_and_nested_generic_type_references() {
    let java_defs_src = "package alpha.beta;\npublic class Leaf {}\npublic class Inner<T> {}\npublic class Outer<T> {}\n";
    let java_use_src = "package gamma.delta;\nimport alpha.beta.Outer;\nimport alpha.beta.Inner;\nimport alpha.beta.Leaf;\npublic class Holder {\n    Outer<Inner<Leaf>> field1;\n    alpha.beta.Outer<alpha.beta.Inner<Leaf>> field2;\n}\n";
    let kt_use_src = "package gamma.delta\nimport alpha.beta.Outer\nimport alpha.beta.Inner\nimport alpha.beta.Leaf\nclass KtHolder {\n    val f1: Outer<Inner<Leaf>>? = null\n    val f2: alpha.beta.Outer<alpha.beta.Inner<Leaf>>? = null\n}\n";
    let mut db = TestDb::new();
    let (defs_file, _) = db.add_java(java_defs_src);
    let (juse_file, _) = db.add_java(java_use_src);
    let (kt_file, _) = db.add_kotlin(kt_use_src);
    db.seal_workspace();

    let pkg_alpha = sym_at(db.db(), defs_file, java_defs_src, "alpha.");
    let pkg_ab = sym_at(db.db(), defs_file, java_defs_src, "beta;");
    let pkg_gamma = sym_at(db.db(), juse_file, java_use_src, "gamma.");
    let pkg_gd = sym_at(db.db(), juse_file, java_use_src, "delta;");
    let outer = sym_at(db.db(), defs_file, java_defs_src, "Outer<");
    let inner = sym_at(db.db(), defs_file, java_defs_src, "Inner<");
    let leaf = sym_at(db.db(), defs_file, java_defs_src, "Leaf {");

    for (file, src) in [(juse_file, java_use_src), (kt_file, kt_use_src)] {
        let idx = file_references(db.db(), file);
        assert_eq!(
            text_kinds(src, idx.of(&pkg_gamma)),
            vec![("gamma", ReferenceKind::Declaration)]
        );
        assert_eq!(
            text_kinds(src, idx.of(&pkg_gd)),
            vec![("delta", ReferenceKind::Declaration)]
        );
        assert_eq!(
            text_kinds(src, idx.of(&outer)),
            vec![
                ("Outer", ReferenceKind::Import),
                ("Outer", ReferenceKind::TypeRef),
                ("Outer", ReferenceKind::TypeRef)
            ]
        );
        assert_eq!(
            text_kinds(src, idx.of(&inner)),
            vec![
                ("Inner", ReferenceKind::Import),
                ("Inner", ReferenceKind::TypeRef),
                ("Inner", ReferenceKind::TypeRef)
            ]
        );
        assert_eq!(
            text_kinds(src, idx.of(&leaf)),
            vec![
                ("Leaf", ReferenceKind::Import),
                ("Leaf", ReferenceKind::TypeRef),
                ("Leaf", ReferenceKind::TypeRef)
            ]
        );
        assert_eq!(
            idx.of(&pkg_alpha)
                .iter()
                .filter(|&&(_, k)| k == ReferenceKind::TypeRef)
                .count(),
            2
        );
        assert_eq!(
            idx.of(&pkg_ab)
                .iter()
                .filter(|&&(_, k)| k == ReferenceKind::Import)
                .count(),
            3
        );
    }
}

#[test]
fn kotlin_java_property_callee_sets_is_property_callee_and_use_site() {
    let java_src = "package prop;\npublic class Host {\n    public Handler getCallback() { return null; }\n    public void trigger() {}\n    public void direct(Host h) { h.trigger(); }\n}\n";
    let kt_src = "package prop\nclass Handler { operator fun invoke(x: Int): Int = x }\nfun exercise(h: Host): Int {\n    val invoked = h.callback(1)\n    val getterCall = h.getCallback()\n    val propRead = h.callback\n    h.trigger()\n    return invoked\n}\n";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let getter_sym = sym_at(db.db(), java_file, java_src, "getCallback()");
    let kindex = file_references(db.db(), kt_file);
    let prop_call_tok = token_at_offset(
        db.db(),
        kt_file,
        offset_of(kt_src, "h.callback(1)") + TextSize::from(2),
    );
    let getter_call_tok = token_at_offset(
        db.db(),
        kt_file,
        offset_of(kt_src, "h.getCallback()") + TextSize::from(2),
    );
    let prop_read_tok = token_at_offset(
        db.db(),
        kt_file,
        offset_of(kt_src, "h.callback\n") + TextSize::from(2),
    );
    let trigger_tok = token_at_offset(
        db.db(),
        kt_file,
        offset_of(kt_src, "h.trigger()") + TextSize::from(2),
    );
    let java_call_tok = token_at_offset(
        db.db(),
        java_file,
        offset_of(java_src, "h.trigger()") + TextSize::from(2),
    );

    assert!(kindex.is_property_callee(prop_call_tok.text_range()));
    assert!(!kindex.is_property_callee(getter_call_tok.text_range()));
    assert!(!kindex.is_property_callee(prop_read_tok.text_range()));
    assert!(!kindex.is_property_callee(trigger_tok.text_range()));

    assert_eq!(
        use_site(db.db(), kt_file, &prop_call_tok),
        UseSite::KotlinProperty
    );
    assert_eq!(
        use_site(db.db(), kt_file, &getter_call_tok),
        UseSite::Kotlin
    );
    assert_eq!(
        use_site(db.db(), kt_file, &prop_read_tok),
        UseSite::KotlinProperty
    );
    assert_eq!(use_site(db.db(), kt_file, &trigger_tok), UseSite::Kotlin);
    assert_eq!(use_site(db.db(), java_file, &java_call_tok), UseSite::Java);
    assert_eq!(
        text_kinds(kt_src, kindex.of(&getter_sym)),
        vec![
            ("callback", ReferenceKind::Read),
            ("getCallback", ReferenceKind::Read),
            ("callback", ReferenceKind::Read)
        ]
    );
}
