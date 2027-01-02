// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::navigation::lookup`.

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_salsa::{AvailabilityLevel, DeclOrigin, TestDb};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_symbols::body_classes::body_class_at;
use vlie_analysis_symbols::navigation::{
    constructor_keyword, declaration_symbol, def_name, delegation_symbol_at, identifier_at,
    lookup_symbols, name_at, named_symbols_at, projected_in_body, symbol_at, symbol_at_level,
    symbol_view, symbols_at, use_at, view_of,
};

use crate::support::{
    full_root, nth_offset, offset_of, single_java_sealed, single_kotlin_sealed, token_at_needle,
    token_at_offset,
};

/// The keyword of a constructor invocation leads to its constructor,
/// whatever stands before it, and the keyword of a method call doesn't.
#[test]
fn the_keyword_of_a_constructor_invocation_names_its_constructor() {
    for (call, constructor) in [
        ("this(1);", Some("Sub(int n)")),
        ("<String>this(1);", Some("Sub(int n)")),
        ("outer.super(1);", Some("In(int n)")),
        ("outer.<String>super(1);", Some("In(int n)")),
        ("this.<String>m(1);", None),
        ("super.<String>m(1);", None),
    ] {
        let text = format!(
            "class Outer {{ class In {{ <T> In(int n) {{}} <T> void m(int n) {{}} }} }}\n\
                 class Sub extends Outer.In {{\n    \
                 <T> Sub(int n) {{ new Outer().super(n); }}\n    \
                 Sub(Outer outer) {{ {call} }}\n}}",
        );
        check(&text, call, constructor);
    }
    for call in ["super(1);", "<String>super(1);"] {
        let text = format!(
            "class Base {{ <T> Base(int n) {{}} Base() {{}} }}\n\
                 class Sub extends Base {{ Sub() {{ {call} }} }}",
        );
        check(&text, call, Some("Base(int n)"));
    }
}

fn check(text: &str, call: &str, constructor: Option<&str>) {
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let db = db.db();
    let offset = |needle: &str| TextSize::try_from(text.find(needle).unwrap()).unwrap();
    let keyword = if call.contains("super") {
        "super"
    } else {
        "this"
    };
    let at = offset(call) + TextSize::try_from(call.find(keyword).unwrap()).unwrap();
    let expected = constructor.map(|needle| symbol_at(db, file, offset(needle)).unwrap());
    assert!(delegation_symbol_at(db, file, at) == expected, "{call}");
    let definitions: Vec<_> = expected.into_iter().collect();
    assert!(lookup_symbols(db, file, at, true) == definitions, "{call}");
    let name = name_at(db, file, at).map(|range| &text[range]);
    assert_eq!(name, constructor.map(|_| keyword), "{call}");
}

#[test]
fn java_declarations_and_references_resolve_every_symbol_kind() {
    let source = "\
package demo.pkg;
enum Color { RED }
class Box<T> {
    int count;
    T item;
    Box(int seed, T initial) {
        this.count = seed;
        this.item = initial;
    }
    T getItem() { return item; }
    void useAll(Box<Color> b) {
        int local = b.count;
        Color c = Color.RED;
        Box<Color> created = new Box<Color>(local, c);
        Color pulled = created.getItem();
        var cls = Box.class;
    }
}
";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let pkg_demo = symbol_at(db, file, offset_of(source, "demo")).expect("package demo");
    let pkg_full = symbol_at(db, file, offset_of(source, "pkg")).expect("package demo.pkg");
    assert!(matches!(pkg_demo, DefKind::Package(n) if n.text(db) == "demo"));
    assert!(matches!(pkg_full, DefKind::Package(n) if n.text(db) == "demo.pkg"));

    let color_decl = symbol_at(db, file, offset_of(source, "Color {")).expect("Color decl");
    let red_decl = symbol_at(db, file, offset_of(source, "RED }")).expect("RED decl");
    let box_decl = symbol_at(db, file, offset_of(source, "Box<T>")).expect("Box decl");
    let t_decl = symbol_at(db, file, offset_of(source, "T>")).expect("T decl");
    assert!(matches!(color_decl, DefKind::Type(_)));
    assert!(matches!(red_decl, DefKind::Field(_)));
    assert!(matches!(box_decl, DefKind::Type(_)));
    assert!(matches!(t_decl, DefKind::TypeParam { index: 0, .. }));

    assert!(symbol_at(db, file, offset_of(source, "T item")) == Some(t_decl));
    assert!(symbol_at(db, file, offset_of(source, "T getItem")) == Some(t_decl));

    let count_decl = symbol_at(db, file, offset_of(source, "count;")).expect("count decl");
    let ctor_decl = symbol_at(db, file, offset_of(source, "Box(int")).expect("Box ctor decl");
    let seed_decl = symbol_at(db, file, offset_of(source, "seed,")).expect("seed param");
    let get_item_decl = symbol_at(db, file, offset_of(source, "getItem() {")).expect("getItem");
    let local_decl = symbol_at(db, file, offset_of(source, "local =")).expect("local decl");
    assert!(matches!(count_decl, DefKind::Field(_)));
    assert!(matches!(ctor_decl, DefKind::Constructor(_)));
    assert!(matches!(seed_decl, DefKind::Local { .. }));
    assert!(matches!(get_item_decl, DefKind::Function(_)));
    assert!(matches!(local_decl, DefKind::Local { .. }));

    assert!(symbol_at(db, file, offset_of(source, "seed;")) == Some(seed_decl));
    assert!(
        symbol_at(
            db,
            file,
            offset_of(source, "this.count") + TextSize::from(5)
        ) == Some(count_decl)
    );
    assert!(
        symbol_at(db, file, offset_of(source, "b.count") + TextSize::from(2)) == Some(count_decl)
    );
    assert!(symbol_at(db, file, offset_of(source, "Color.RED")) == Some(color_decl));
    assert!(
        symbol_at(db, file, offset_of(source, "Color.RED") + TextSize::from(6)) == Some(red_decl)
    );
    assert!(
        symbol_at(
            db,
            file,
            offset_of(source, "new Box<Color>") + TextSize::from(4)
        ) == Some(ctor_decl)
    );
    assert!(symbol_at(db, file, offset_of(source, "local,")) == Some(local_decl));
    assert!(
        symbol_at(
            db,
            file,
            offset_of(source, "created.getItem()") + TextSize::from(8)
        ) == Some(get_item_decl)
    );
    assert!(symbol_at(db, file, offset_of(source, "Box.class")) == Some(box_decl));
}

#[test]
fn kotlin_declarations_and_references_resolve_every_symbol_kind() {
    let source = "\
package kt.demo
enum class Mode { FAST }
class Item { fun weight(): Int = 1 }
class Box<T>(val value: T, raw: Int) { val doubled = raw }
typealias ItemBox = Box<Item>
val topConst = 5
fun topHelper(): Int = topConst
fun exercise(b: ItemBox): Int {
    val local = b.value
    val m = Mode.FAST
    val constructed = Box(Item(), topHelper())
    val kref = Box::class
    return local.weight()
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let pkg = symbol_at(db, file, offset_of(source, "demo")).expect("package kt.demo");
    assert!(matches!(pkg, DefKind::Package(n) if n.text(db) == "kt.demo"));

    let mode_decl = symbol_at(db, file, offset_of(source, "Mode {")).expect("Mode");
    let fast_decl = symbol_at(db, file, offset_of(source, "FAST }")).expect("FAST");
    let item_decl = symbol_at(db, file, offset_of(source, "Item {")).expect("Item");
    let weight_decl = symbol_at(db, file, offset_of(source, "weight():")).expect("weight");
    let box_decl = symbol_at(db, file, offset_of(source, "Box<T>")).expect("Box");
    let t_decl = symbol_at(db, file, offset_of(source, "T>(")).expect("T");
    let value_decl = symbol_at(db, file, offset_of(source, "value: T")).expect("value");
    let raw_decl = symbol_at(db, file, offset_of(source, "raw: Int")).expect("raw");
    let alias_decl = symbol_at(db, file, offset_of(source, "ItemBox =")).expect("ItemBox");
    let top_const = symbol_at(db, file, offset_of(source, "topConst =")).expect("topConst");
    let top_helper = symbol_at(db, file, offset_of(source, "topHelper():")).expect("topHelper");

    assert!(matches!(mode_decl, DefKind::Type(_)));
    assert!(matches!(fast_decl, DefKind::Field(_)));
    assert!(matches!(item_decl, DefKind::Type(_)));
    assert!(matches!(weight_decl, DefKind::Function(_)));
    assert!(matches!(box_decl, DefKind::Type(_)));
    assert!(matches!(t_decl, DefKind::TypeParam { index: 0, .. }));
    assert!(matches!(value_decl, DefKind::Property(_)));
    assert!(matches!(raw_decl, DefKind::Local { .. }));
    assert!(matches!(alias_decl, DefKind::TypeAlias(_)));
    assert!(matches!(top_const, DefKind::Property(_)));
    assert!(matches!(top_helper, DefKind::Function(_)));

    assert!(symbol_at(db, file, offset_of(source, "ItemBox)")) == Some(alias_decl));
    assert!(symbol_at(db, file, offset_of(source, "topConst\n")) == Some(top_const));
    assert!(symbol_at(db, file, offset_of(source, "topHelper()")) == Some(top_helper));
    assert!(
        symbol_at(db, file, offset_of(source, "b.value") + TextSize::from(2)) == Some(value_decl)
    );
    assert!(symbol_at(db, file, offset_of(source, "Mode.FAST")) == Some(mode_decl));
    assert!(
        symbol_at(db, file, offset_of(source, "Mode.FAST") + TextSize::from(5)) == Some(fast_decl)
    );

    let ctor_call = symbol_at(db, file, offset_of(source, "Box(Item()")).expect("Box ctor");
    assert!(matches!(ctor_call, DefKind::Constructor(_)));
    assert_eq!(
        def_name(db, symbol_view(db, file), &ctor_call).as_deref(),
        Some("Box")
    );
    assert!(symbol_at(db, file, offset_of(source, "Box::class")) == Some(box_decl));
    assert!(
        symbol_at(
            db,
            file,
            offset_of(source, "local.weight()") + TextSize::from(6)
        ) == Some(weight_decl)
    );
}

#[test]
fn kotlin_safe_call_named_arguments_lambda_params_and_operators() {
    let source = "\
class Vec {
    operator fun plus(other: Vec): Vec = this
    fun ping(): Int = 1
}
fun greet(who: Vec, times: Int): Int = times
fun applyVec(f: (Vec) -> Vec, v: Vec): Vec = f(v)
fun run(a: Vec?, b: Vec) {
    val p = a?.ping()
    val g = greet(who = b, times = 3)
    val mapped = applyVec({ item -> item }, b)
    val sum = b+b
    val spaced = a?.ping()
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let plus_decl = symbol_at(db, file, offset_of(source, "plus(")).expect("plus");
    let ping_decl = symbol_at(db, file, offset_of(source, "ping():")).expect("ping");
    let who_decl = symbol_at(db, file, offset_of(source, "who: Vec")).expect("who");
    let times_decl = symbol_at(db, file, offset_of(source, "times: Int")).expect("times");
    let b_param = symbol_at(db, file, offset_of(source, "b: Vec)")).expect("b param");

    assert!(
        symbol_at(db, file, offset_of(source, "a?.ping()") + TextSize::from(3)) == Some(ping_decl)
    );
    assert!(symbol_at(db, file, offset_of(source, "who = b")) == Some(who_decl));
    assert!(symbol_at(db, file, offset_of(source, "times = 3")) == Some(times_decl));

    let item_decl = symbol_at(db, file, offset_of(source, "item ->")).expect("lambda param");
    assert!(matches!(item_decl, DefKind::Local { .. }));
    assert!(
        symbol_at(db, file, offset_of(source, "-> item") + TextSize::from(3)) == Some(item_decl)
    );

    // At boundary between `b` and `+` in `b+b`: `symbols_at` selects `+`, `named_symbols_at` selects `b`.
    let plus_at = offset_of(source, "b+b") + TextSize::from(1);
    assert!(symbol_at(db, file, plus_at) == Some(plus_decl));
    assert!(symbols_at(db, file, plus_at) == vec![plus_decl]);
    assert!(named_symbols_at(db, file, plus_at) == vec![b_param]);
    assert_eq!(name_at(db, file, plus_at).map(|r| &source[r]), Some("+"));

    let spaced_src = "class Vec { operator fun plus(o: Vec): Vec = this }\nfun f(a: Vec, b: Vec) { val s = a + b }\n";
    let (db2, file2) = single_kotlin_sealed(spaced_src);
    let plus2 = offset_of(spaced_src, " + ") + TextSize::from(1);
    assert!(symbol_at(db2.db(), file2, plus2).is_some());
    assert!(named_symbols_at(db2.db(), file2, plus2).is_empty());
}

#[test]
fn kotlin_delegated_property_by_keyword_resolves_get_value_only_at_full_semantic() {
    let source = "\
class Delegate {
    operator fun getValue(thisRef: Any?, prop: Any?): Int = 1
}
class Host {
    val answer: Int by Delegate()
}
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let get_value = symbol_at(db, file, offset_of(source, "getValue")).expect("getValue");
    let by_at = offset_of(source, "by Delegate");
    assert!(symbol_at(db, file, by_at) == Some(get_value));
    assert!(symbol_at_level(db, AvailabilityLevel::FullSemantic, file, by_at) == Some(get_value));
    assert!(symbol_at_level(db, AvailabilityLevel::FullyParsed, file, by_at).is_none());
    // `by` is lexed as a soft-keyword IDENT, so `named_symbols_at` also resolves it.
    assert!(named_symbols_at(db, file, by_at) == vec![get_value]);
    assert_eq!(name_at(db, file, by_at).map(|r| &source[r]), Some("by"));
}

#[test]
fn kotlin_compound_assignment_and_increment_on_java_property_return_getter_and_setter() {
    let java_src = "\
public class Counter {
    public Num getValue() { return null; }
    public void setValue(Num v) {}
}
";
    let kt_src = "\
class Num {
    operator fun plus(other: Num): Num = this
    operator fun inc(): Num = this
}
fun mutate(c: Counter, delta: Num) {
    c.value += delta
    c.value++
    c.value = delta
    val read = c.value
}
";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();
    let db = db.db();

    let getter = symbol_at(db, java_file, offset_of(java_src, "getValue")).expect("getValue");
    let setter = symbol_at(db, java_file, offset_of(java_src, "setValue")).expect("setValue");
    assert!(getter != setter);

    let compound_at = offset_of(kt_src, "c.value += delta") + TextSize::from(2);
    assert!(symbols_at(db, kt_file, compound_at) == vec![getter, setter]);
    assert!(named_symbols_at(db, kt_file, compound_at) == vec![getter, setter]);
    assert!(lookup_symbols(db, kt_file, compound_at, false) == vec![getter, setter]);
    assert!(symbol_at(db, kt_file, compound_at) == Some(getter));

    let inc_at = offset_of(kt_src, "c.value++") + TextSize::from(2);
    assert!(symbols_at(db, kt_file, inc_at) == vec![getter, setter]);
    assert!(named_symbols_at(db, kt_file, inc_at) == vec![getter, setter]);

    let assign_at = offset_of(kt_src, "c.value = delta") + TextSize::from(2);
    assert!(symbols_at(db, kt_file, assign_at) == vec![setter]);

    let read_at = offset_of(kt_src, "val read = c.value") + TextSize::from(13);
    assert!(symbols_at(db, kt_file, read_at) == vec![getter]);
}

#[test]
fn lookup_symbols_overloads_flag_returns_candidates_when_no_overload_matches() {
    let java_src = "\
class A {}
class B {}
class Over {
    void pick(A a) {}
    void pick(B b) {}
    void test(A a) { pick(a); pick(null); }
}
";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();

    let pick_a = symbol_at(db_j, file_j, offset_of(java_src, "pick(A")).expect("pick(A)");
    let pick_b = symbol_at(db_j, file_j, offset_of(java_src, "pick(B")).expect("pick(B)");
    assert!(lookup_symbols(db_j, file_j, offset_of(java_src, "pick(a)"), false) == vec![pick_a]);
    assert!(lookup_symbols(db_j, file_j, offset_of(java_src, "pick(a)"), true) == vec![pick_a]);
    let single_or_none = lookup_symbols(db_j, file_j, offset_of(java_src, "pick(null)"), false);
    assert!(single_or_none.len() <= 1);
    let candidates = lookup_symbols(db_j, file_j, offset_of(java_src, "pick(null)"), true);
    assert_eq!(candidates.len(), 2);
    assert!(candidates.contains(&pick_a) && candidates.contains(&pick_b));

    let kt_src = "\
class A
class B
class KOver {
    fun pick(a: A) {}
    fun pick(b: B) {}
    fun test(b: B) { pick(b); pick() }
}
";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();

    let k_a = symbol_at(db_k, file_k, offset_of(kt_src, "pick(a:")).expect("k pick(A)");
    let k_b = symbol_at(db_k, file_k, offset_of(kt_src, "pick(b:")).expect("k pick(B)");
    assert!(lookup_symbols(db_k, file_k, offset_of(kt_src, "pick(b)"), false) == vec![k_b]);
    let k_single_or_none = lookup_symbols(db_k, file_k, offset_of(kt_src, "pick()"), false);
    assert!(k_single_or_none.len() <= 1);
    let k_candidates = lookup_symbols(db_k, file_k, offset_of(kt_src, "pick()"), true);
    assert_eq!(k_candidates.len(), 2);
    assert!(k_candidates.contains(&k_a) && k_candidates.contains(&k_b));
}

#[test]
fn delegation_name_at_and_delegation_symbol_at_handle_kotlin_and_non_delegation_tokens() {
    let kt_src = "\
open class Base(x: Int) {
    constructor() : this(0)
    fun self() = this
}
class Sub : Base {
    constructor(x: Int) : super(x)
    constructor() : this(1)
}
";
    let (db, file) = single_kotlin_sealed(kt_src);
    let db = db.db();

    // `name_at` recognizes Kotlin secondary-constructor `this`/`super` delegation keywords.
    assert_eq!(
        name_at(db, file, offset_of(kt_src, "this(0)")).map(|r| &kt_src[r]),
        Some("this")
    );
    assert_eq!(
        name_at(db, file, offset_of(kt_src, "super(x)")).map(|r| &kt_src[r]),
        Some("super")
    );
    assert_eq!(
        name_at(db, file, offset_of(kt_src, "this(1)")).map(|r| &kt_src[r]),
        Some("this")
    );

    // Kotlin constructor delegation keywords resolve to the delegated constructors.
    let sub_ctor_x =
        symbol_at(db, file, offset_of(kt_src, "constructor(x: Int)")).expect("Sub(Int)");
    assert!(matches!(
        delegation_symbol_at(db, file, offset_of(kt_src, "this(0)")),
        Some(DefKind::Constructor(_))
    ));
    assert!(matches!(
        delegation_symbol_at(db, file, offset_of(kt_src, "super(x)")),
        Some(DefKind::Constructor(_))
    ));
    assert!(delegation_symbol_at(db, file, offset_of(kt_src, "this(1)")) == Some(sub_ctor_x));
    assert!(lookup_symbols(db, file, offset_of(kt_src, "this(1)"), true) == vec![sub_ctor_x]);

    // Plain `this` expression outside delegation call is neither `name_at` nor `delegation_symbol_at`.
    let plain_this = offset_of(kt_src, "= this") + TextSize::from(2);
    assert_eq!(name_at(db, file, plain_this), None);
    assert!(delegation_symbol_at(db, file, plain_this).is_none());
    assert!(delegation_symbol_at(db, file, offset_of(kt_src, "Base(")).is_none());
}

#[test]
fn delegation_symbol_at_and_name_at_handle_kotlin_local_super_and_java_delegations() {
    let kt_src = "\
fun host() {
    open class LocalBase(x: Int) {
        constructor(x: Int, y: Int) : this(x + y)
    }
    class LocalSub : LocalBase {
        constructor(a: Int) : super(a)
        constructor(a: Int, b: Int) : super(a, b)
        constructor() : this(1)
    }
}
";
    let (db, file) = single_kotlin_sealed(kt_src);
    let db = db.db();

    let local_base = body_class_at(db, file, offset_of(kt_src, "LocalBase(")).expect("LocalBase");
    let local_sub = body_class_at(db, file, offset_of(kt_src, "LocalSub :")).expect("LocalSub");
    assert!(matches!(local_base.origin(db), DeclOrigin::Local { .. }));
    assert!(matches!(local_sub.origin(db), DeclOrigin::Local { .. }));

    assert_eq!(
        name_at(db, file, offset_of(kt_src, "super(a)")).map(|r| &kt_src[r]),
        Some("super")
    );
    assert_eq!(
        name_at(db, file, offset_of(kt_src, "super(a, b)")).map(|r| &kt_src[r]),
        Some("super")
    );
    assert_eq!(
        name_at(db, file, offset_of(kt_src, "this(1)")).map(|r| &kt_src[r]),
        Some("this")
    );

    let super_one =
        delegation_symbol_at(db, file, offset_of(kt_src, "super(a)")).expect("super(a) ctor");
    let super_two =
        delegation_symbol_at(db, file, offset_of(kt_src, "super(a, b)")).expect("super(a, b) ctor");
    let this_one =
        delegation_symbol_at(db, file, offset_of(kt_src, "this(1)")).expect("this(1) ctor");
    assert!(matches!(super_one, DefKind::Constructor(m) if m.owner == local_base));
    assert!(matches!(super_two, DefKind::Constructor(m) if m.owner == local_base));
    assert!(
        super_one != super_two,
        "distinct local superclass constructors"
    );
    assert!(matches!(this_one, DefKind::Constructor(m) if m.owner == local_sub));
    assert!(lookup_symbols(db, file, offset_of(kt_src, "super(a)"), true) == vec![super_one]);
    assert!(lookup_symbols(db, file, offset_of(kt_src, "super(a, b)"), true) == vec![super_two]);
    assert!(lookup_symbols(db, file, offset_of(kt_src, "this(1)"), true) == vec![this_one]);

    let java_src = "\
class JBase {
    JBase(int x) {}
    JBase() { this(0); }
    int self() { return this.hashCode(); }
}
class JSub extends JBase {
    JSub(int x) { super(x); }
    JSub() { this(1); }
}
";
    let (jdb, jfile) = single_java_sealed(java_src);
    let jdb = jdb.db();
    let base_int = symbol_at(jdb, jfile, offset_of(java_src, "JBase(int")).expect("JBase(int)");
    let sub_int = symbol_at(jdb, jfile, offset_of(java_src, "JSub(int")).expect("JSub(int)");

    for (needle, kw, expected) in [
        ("this(0)", "this", base_int),
        ("super(x)", "super", base_int),
        ("this(1)", "this", sub_int),
    ] {
        let at = offset_of(java_src, needle);
        assert_eq!(
            name_at(jdb, jfile, at).map(|r| &java_src[r]),
            Some(kw),
            "{needle}"
        );
        assert!(
            delegation_symbol_at(jdb, jfile, at) == Some(expected),
            "{needle}"
        );
        assert!(
            lookup_symbols(jdb, jfile, at, true) == vec![expected],
            "{needle}"
        );
    }

    let non_deleg = offset_of(java_src, "this.hashCode()");
    assert_eq!(name_at(jdb, jfile, non_deleg), None);
    assert!(delegation_symbol_at(jdb, jfile, non_deleg).is_none());
}

#[test]
fn symbol_at_level_gates_declarations_headers_and_body_expressions() {
    let source = "\
class Base {}
class Derived extends Base {
    int helper() { return 1; }
    int caller() { return helper(); }
}
";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let decl_at = offset_of(source, "Derived");
    let header_ref_at = offset_of(source, "extends Base") + TextSize::from(8);
    let body_call_at = offset_of(source, "return helper()") + TextSize::from(7);

    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
    ] {
        assert!(symbol_at_level(db, level, file, decl_at).is_none());
        assert!(symbol_at_level(db, level, file, header_ref_at).is_none());
        assert!(symbol_at_level(db, level, file, body_call_at).is_none());
    }

    let base_sym = symbol_at_level(
        db,
        AvailabilityLevel::FullyParsed,
        file,
        offset_of(source, "Base {"),
    )
    .expect("Base at FullyParsed");
    assert!(symbol_at_level(db, AvailabilityLevel::FullyParsed, file, decl_at).is_some());
    assert!(
        symbol_at_level(db, AvailabilityLevel::FullyParsed, file, header_ref_at) == Some(base_sym)
    );
    assert!(symbol_at_level(db, AvailabilityLevel::FullyParsed, file, body_call_at).is_none());

    let helper_decl = symbol_at_level(
        db,
        AvailabilityLevel::FullSemantic,
        file,
        offset_of(source, "helper() {"),
    )
    .expect("helper");
    assert!(
        symbol_at_level(db, AvailabilityLevel::FullSemantic, file, body_call_at)
            == Some(helper_decl)
    );
}

#[test]
fn constructor_keyword_name_at_use_at_and_identifier_at_handle_edge_cases() {
    let source = "\
class Explicit constructor(val x: Int) {
    constructor() : this(0)
    fun constructor() {}
}
class Op { operator fun plus(o: Op): Op = this }
fun expr(a: Op, b: Op) { val r = a+b }
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();
    let root = full_root(db, file);

    let primary_at = nth_offset(source, "constructor", 0);
    let secondary_at = nth_offset(source, "constructor", 1);
    let fun_at = nth_offset(source, "constructor", 2);

    assert!(constructor_keyword(&token_at_offset(&root, primary_at)));
    assert!(constructor_keyword(&token_at_offset(&root, secondary_at)));
    assert!(!constructor_keyword(&token_at_offset(&root, fun_at)));
    assert!(!constructor_keyword(&token_at_needle(
        db, file, source, "Explicit"
    )));

    assert_eq!(name_at(db, file, primary_at), None);
    assert_eq!(name_at(db, file, secondary_at), None);
    assert_eq!(
        name_at(db, file, fun_at).map(|r| &source[r]),
        Some("constructor")
    );
    assert_eq!(
        name_at(db, file, offset_of(source, "Explicit")).map(|r| &source[r]),
        Some("Explicit")
    );

    let boundary = offset_of(source, "a+b") + TextSize::from(1);
    assert_eq!(
        use_at(&root, boundary)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("+")
    );
    assert_eq!(
        identifier_at(&root, boundary)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("a")
    );

    let after_plus = offset_of(source, "a+b") + TextSize::from(2);
    assert_eq!(
        use_at(&root, after_plus)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("b")
    );
    assert_eq!(
        identifier_at(&root, after_plus)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("b")
    );

    let eof = TextSize::try_from(source.len()).expect("len");
    assert!(use_at(&root, eof).is_none());
    assert!(identifier_at(&root, eof).is_none());
}

#[test]
fn projected_in_body_exposes_jvm_accessors_for_java_calling_kotlin_and_kotlin_calling_java() {
    let kt_src = "class KtData(var count: Int) { fun greet(): Int = count }\nfun readJava(j: JavaBox): Int = j.size\n";
    let java_src = "\
public class JavaBox {
    public int getSize() { return 1; }
    void callKt(KtData d) {
        int a = d.getCount();
        d.setCount(a);
        int g = d.greet();
    }
}
";
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();
    let db = db.db();

    let kt_prop = symbol_at(db, kt_file, offset_of(kt_src, "count: Int")).expect("KtData.count");
    let kt_greet = symbol_at(db, kt_file, offset_of(kt_src, "greet():")).expect("KtData.greet");
    let java_getter =
        symbol_at(db, java_file, offset_of(java_src, "getSize")).expect("JavaBox.getSize");

    let get_tok = token_at_needle(db, java_file, java_src, "getCount");
    assert!(symbol_at(db, java_file, offset_of(java_src, "getCount")) == Some(kt_prop));
    let proj_get = projected_in_body(db, java_file, &get_tok).expect("projected getCount");
    assert!(matches!(proj_get, DefKind::Function(_)));
    assert_eq!(
        def_name(db, view_of(db, java_file), &proj_get).as_deref(),
        Some("getCount")
    );

    let set_tok = token_at_needle(db, java_file, java_src, "setCount");
    assert!(symbol_at(db, java_file, offset_of(java_src, "setCount")) == Some(kt_prop));
    let proj_set = projected_in_body(db, java_file, &set_tok).expect("projected setCount");
    assert!(matches!(proj_set, DefKind::Function(_)));
    assert_eq!(
        def_name(db, view_of(db, java_file), &proj_set).as_deref(),
        Some("setCount")
    );

    let greet_tok = token_at_needle(db, java_file, java_src, "greet");
    assert!(symbol_at(db, java_file, offset_of(java_src, "greet")) == Some(kt_greet));
    let proj_greet = projected_in_body(db, java_file, &greet_tok).expect("projected greet");
    assert_eq!(
        def_name(db, view_of(db, java_file), &proj_greet).as_deref(),
        Some("greet")
    );

    let size_tok = token_at_needle(db, kt_file, kt_src, "size");
    assert!(projected_in_body(db, kt_file, &size_tok) == Some(java_getter));
}

#[test]
fn declaration_symbol_covers_header_params_locals_foreach_and_body_class_members() {
    let java_src = "\
class Base {}
record Pair(int x) {}
class Host {
    void work(int[] nums) {
        int local = 1;
        for (int elem : nums) { int r = local + elem; }
        class Local {
            int fieldInLocal = 2;
            int methodInLocal() { return fieldInLocal; }
        }
        Base anon = new Base() {
            int fieldInAnon = 3;
            void methodInAnon() {}
        };
    }
}
";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();

    assert!(matches!(
        declaration_symbol(db_j, file_j, &token_at_needle(db_j, file_j, java_src, "x)")),
        Some(DefKind::Field(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "local =")
        ),
        Some(DefKind::Local { .. })
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "elem :")
        ),
        Some(DefKind::Local { .. })
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "fieldInLocal")
        ),
        Some(DefKind::Field(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "methodInLocal")
        ),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "fieldInAnon")
        ),
        Some(DefKind::Field(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "methodInAnon")
        ),
        Some(DefKind::Function(_))
    ));
    assert!(
        declaration_symbol(
            db_j,
            file_j,
            &token_at_needle(db_j, file_j, java_src, "local +")
        )
        .is_none()
    );

    let kt_src = "\
interface Action { fun act() }
class Outer(val prop: Int, plain: Int) { val used = plain }
fun run() {
    class KLocal(val lp: Int) { val bodyVal = lp; fun localFun() = bodyVal }
    val obj = object : Action { val anonVal = 1; override fun act() {} }
}
";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();

    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_needle(db_k, file_k, kt_src, "prop:")
        ),
        Some(DefKind::Property(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_needle(db_k, file_k, kt_src, "plain:")
        ),
        Some(DefKind::Local { .. })
    ));
    assert!(matches!(
        declaration_symbol(db_k, file_k, &token_at_needle(db_k, file_k, kt_src, "lp:")),
        Some(DefKind::Property(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_needle(db_k, file_k, kt_src, "bodyVal =")
        ),
        Some(DefKind::Property(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_needle(db_k, file_k, kt_src, "localFun")
        ),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_needle(db_k, file_k, kt_src, "anonVal")
        ),
        Some(DefKind::Property(_))
    ));
    let root_k = full_root(db_k, file_k);
    assert!(matches!(
        declaration_symbol(
            db_k,
            file_k,
            &token_at_offset(&root_k, nth_offset(kt_src, "act", 1))
        ),
        Some(DefKind::Function(_))
    ));
}

#[test]
fn annotations_resolve_annotation_type_and_elements_through_symbol_at() {
    let java_src = "@interface MyAnno { int level(); }\n@MyAnno(level = 2)\nclass Annotated {}\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let anno_decl = symbol_at(db_j, file_j, offset_of(java_src, "MyAnno {")).expect("MyAnno");
    let elem_decl = symbol_at(db_j, file_j, offset_of(java_src, "level()")).expect("level");
    assert!(
        symbol_at(
            db_j,
            file_j,
            offset_of(java_src, "@MyAnno") + TextSize::from(1)
        ) == Some(anno_decl)
    );
    assert!(symbol_at(db_j, file_j, offset_of(java_src, "level = 2")) == Some(elem_decl));
    assert!(
        full_root(db_j, file_j)
            .descendants()
            .any(|n| n.kind() == SyntaxKind::ANNOTATION)
    );

    let kt_src = "annotation class KAnno(val tag: Int)\n@KAnno(tag = 3)\nclass KAnnotated\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let db_k = db_k.db();
    let k_anno = symbol_at(db_k, file_k, offset_of(kt_src, "KAnno(")).expect("KAnno");
    let k_tag = symbol_at(db_k, file_k, offset_of(kt_src, "tag: Int")).expect("tag");
    assert!(
        symbol_at(
            db_k,
            file_k,
            offset_of(kt_src, "@KAnno") + TextSize::from(1)
        ) == Some(k_anno)
    );
    assert!(symbol_at(db_k, file_k, offset_of(kt_src, "tag = 3")) == Some(k_tag));
}
