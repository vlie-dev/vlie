// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::spelling` name rules:
//! `NOT_THE_SAME_ACCESSOR`, `Spellings`, `kotlin_properties`, `UseSite`,
//! `NameRole`, `name_token`, `UseToken`, `use_token`, `operator_use`,
//! `is_operator_use`, and `operator_functions`.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::{declared_here, symbol_at, view_of};
use vlie_analysis_symbols::spelling::{
    NOT_THE_SAME_ACCESSOR, NameRole, Spellings, UseSite, UseToken, is_operator_use,
    kotlin_properties, name_token, operator_functions, operator_use, use_token,
};
use vlie_declaration_index::{ClassViewKey, resolve_type_id, type_decl};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_name_resolution::ConventionName;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Language, Name, SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    db_with_fixture_jars, full_root, nth_offset, offset_of, single_java_sealed,
    single_kotlin_sealed, token_at_needle, token_at_offset,
};

fn declared_at<'db>(db: &'db TestDb, file: SourceFile, src: &str, needle: &str) -> DefKind<'db> {
    let tok = token_at_needle(db.db(), file, src, needle);
    declared_here(db.db(), file, &tok)
        .unwrap_or_else(|| panic!("no declaration at {needle:?} in:\n{src}"))
}

fn spellings_at(db: &TestDb, file: SourceFile, src: &str, needle: &str) -> Spellings {
    let sym = declared_at(db, file, src, needle);
    Spellings::of(db.db(), &sym).unwrap_or_else(|| panic!("no spellings at {needle:?}"))
}

fn node_matching(root: &SyntaxNode, kind: SyntaxKind, needle: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && n.text().to_string().trim() == needle)
        .unwrap_or_else(|| panic!("no {kind:?} matching {needle:?}"))
}

fn ancestor_at(root: &SyntaxNode, kind: SyntaxKind, offset: TextSize) -> SyntaxNode {
    token_at_offset(root, offset)
        .parent_ancestors()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} at {offset:?}"))
}

fn outermost_at(root: &SyntaxNode, kind: SyntaxKind, offset: TextSize) -> SyntaxNode {
    token_at_offset(root, offset)
        .parent_ancestors()
        .filter(|n| n.kind() == kind)
        .last()
        .unwrap_or_else(|| panic!("no {kind:?} at {offset:?}"))
}

fn smol_vec(items: &[&str]) -> Vec<SmolStr> {
    items.iter().map(|s| SmolStr::new(*s)).collect()
}

// ── kotlin_properties ────────────────────────────────────────────────────────

#[test]
fn kotlin_properties_handles_getters_setters_acronyms_and_non_accessors() {
    for (method, expected) in [
        ("getFoo", &["foo"][..]),
        ("isActive", &["isActive"]),
        ("getURL", &["url"]),
        ("getURLs", &["urLs"]),
        ("getHTMLText", &["htmlText"]),
        ("getX", &["x"]),
        ("getAName", &["aName"]),
        ("get_foo", &["_foo"]),
        ("is_ready", &["is_ready"]),
        ("isX", &["isX"]),
        ("setFoo", &["foo", "isFoo"]),
        ("setActive", &["active", "isActive"]),
        ("setURL", &["url", "isURL"]),
        ("setAName", &["aName", "isAName"]),
    ] {
        assert_eq!(
            kotlin_properties(method),
            smol_vec(expected),
            "method={method}"
        );
    }
    for non in [
        "", "get", "is", "set", "getaway", "island", "setup", "getx", "isx", "setx", "compute",
    ] {
        assert!(kotlin_properties(non).is_empty(), "non-accessor {non:?}");
    }
}

// ── Spellings: Java & Kotlin declarations, views, bytecode ───────────────────

#[test]
fn spellings_of_java_getters_setters_non_accessors_and_constructors() {
    let src = r#"
class Bean {
    int getField;
    int getFoo() { return 0; }
    boolean isActive() { return true; }
    String getURL() { return ""; }
    int getX() { return 0; }
    String getAName() { return ""; }
    int get() { return 0; }
    boolean is() { return false; }
    String isX() { return ""; }
    int getBar(int p) { return p; }
    void setFoo(int v) {}
    void setActive(boolean b) {}
    void set() {}
    void setZero() {}
    void setPair(int a, int b) {}
    void compute() {}
}
class getCtor { getCtor() {} }
"#;
    let (db, file) = single_java_sealed(src);

    let get_foo = spellings_at(&db, file, src, "getFoo");
    assert_eq!(get_foo.own().as_str(), "getFoo");
    assert_eq!(get_foo.names(), smol_vec(&["getFoo", "foo"]));
    assert!(get_foo.spells("getFoo") && get_foo.spells("foo") && get_foo.spells("`foo`"));
    assert!(get_foo.names_property("foo") && get_foo.names_property("`foo`"));
    assert!(!get_foo.names_property("getFoo") && !get_foo.spells("bar"));

    let is_active = spellings_at(&db, file, src, "isActive");
    assert_eq!(is_active.names(), smol_vec(&["isActive"]));
    assert!(is_active.names_property("isActive") && !is_active.names_property("active"));

    for (needle, expected) in [
        ("getURL", &["getURL", "url"][..]),
        ("getX", &["getX", "x"]),
        ("getAName", &["getAName", "aName"]),
        ("get()", &["get"]),
        ("is()", &["is"]),
        ("set()", &["set"]),
        ("compute", &["compute"]),
        ("isX", &["isX"]),
        ("getBar", &["getBar", "bar"]),
        ("setFoo", &["setFoo", "foo", "isFoo"]),
        ("setActive", &["setActive", "active", "isActive"]),
        ("setZero", &["setZero", "zero", "isZero"]),
        ("setPair", &["setPair", "pair", "isPair"]),
        ("getField", &["getField"]),
    ] {
        let sp = spellings_at(&db, file, src, needle);
        assert_eq!(sp.names(), smol_vec(expected), "{needle}");
    }
    assert!(spellings_at(&db, file, src, "isX").names_property("isX"));
    assert!(!spellings_at(&db, file, src, "get()").names_property("get"));
    assert!(!spellings_at(&db, file, src, "getField").names_property("field"));

    let ctor_tok = token_at_offset(&full_root(db.db(), file), nth_offset(src, "getCtor", 1));
    let ctor_sym = declared_here(db.db(), file, &ctor_tok).expect("constructor");
    assert!(matches!(ctor_sym, DefKind::Constructor(_)));
    let ctor_sp = Spellings::of(db.db(), &ctor_sym).expect("ctor spellings");
    assert_eq!(ctor_sp.names(), smol_vec(&["getCtor"]));
    assert!(!ctor_sp.names_property("ctor"));
}

#[test]
fn spellings_of_kotlin_properties_functions_objects_and_jvm_annotations() {
    let src = r#"
class Holder {
    val x: Int = 1
    var y: Int = 2
    var isReady: Boolean = false
    @get:JvmName("fetchVal") @set:JvmName("storeVal") var custom: Int = 0
    @JvmField var direct: Int = 0
    private var secret: Int = 0
    @JvmName("renamedHelper") fun helper() {}
}
object Singleton { fun ping() {} }
val topVal: Int = 1
fun topFn() {}
"#;
    let (db, file) = single_kotlin_sealed(src);

    for (needle, expected) in [
        ("x: Int", &["x", "getX"][..]),
        ("y: Int", &["y", "getY", "setY"]),
        ("isReady", &["isReady", "setReady"]),
        ("custom", &["custom", "fetchVal", "storeVal"]),
        ("direct", &["direct"]),
        ("secret", &["secret"]),
        ("helper", &["helper", "renamedHelper"]),
        ("Singleton", &["Singleton", "INSTANCE"]),
        ("topVal", &["topVal", "getTopVal"]),
        ("topFn", &["topFn"]),
    ] {
        let sp = spellings_at(&db, file, src, needle);
        assert_eq!(sp.names(), smol_vec(expected), "needle={needle:?}");
        assert!(sp.spells(&format!("`{}`", sp.own())));
    }
    let sp_x = spellings_at(&db, file, src, "x: Int");
    assert!(sp_x.spells("getX") && !sp_x.spells("setX") && !sp_x.names_property("x"));
}

#[test]
fn spellings_of_in_matches_declared_view_and_handles_bytecode_and_non_named_symbols() {
    let kt_src = "package sample\nclass Box<T>(val item: T) { var count: Int = 0 }\n";
    let java_src =
        "package sample;\nclass Reader { int read(Box<?> b) { return b.getCount(); } }\n";
    let (mut db, kt_file) = db_with_fixture_jars(kt_src, true);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();

    let count = declared_at(&db, kt_file, kt_src, "count");
    let pool_sp = Spellings::of(db.db(), &count).expect("pool");
    let kt_sp = Spellings::of_in(db.db(), view_of(db.db(), kt_file), &count).expect("kt");
    let java_sp = Spellings::of_in(db.db(), view_of(db.db(), java_file), &count).expect("java");
    assert_eq!(pool_sp, kt_sp);
    assert_eq!(pool_sp, java_sp);
    assert_eq!(
        java_sp.names(),
        smol_vec(&["count", "getCount", "setCount"])
    );

    // Bytecode Kotlin property carries `@Metadata` getter spelling.
    let dp_tid = resolve_type_id(db.db(), "com.example", "DataPoint").expect("DataPoint");
    let dp_members = type_decl(db.db(), dp_tid).members(db.db());
    let x_member = dp_members
        .iter()
        .find(|m| m.name.as_str() == "x" && matches!(m.kind, MemberDeclKind::Property { .. }))
        .expect("DataPoint.x");
    let prop_sym = DefKind::Property(MemberId::new(dp_tid, x_member.member_index));
    let prop_sp = Spellings::of(db.db(), &prop_sym).expect("bytecode property spellings");
    assert_eq!(prop_sp.own().as_str(), "x");
    assert!(prop_sp.spells("x") && prop_sp.spells("getX"));

    // Type parameters have no `def_name` -> `None`; packages and types return their simple name.
    let box_tid = resolve_type_id(db.db(), "sample", "Box").expect("sample.Box");
    let tp = DefKind::TypeParam {
        owner: box_tid,
        index: 0,
    };
    assert_eq!(Spellings::of(db.db(), &tp), None);

    let pkg = DefKind::Package(Name::new(db.db(), SmolStr::new("com.example")));
    assert_eq!(
        Spellings::of(db.db(), &pkg).expect("pkg").names(),
        smol_vec(&["example"])
    );

    let box_sym = declared_at(&db, kt_file, kt_src, "Box<T>");
    let box_sp = Spellings::of_in(db.db(), ClassViewKey::POOL, &box_sym).expect("type");
    assert_eq!(box_sp.own().as_str(), "Box");
}

// ── Spellings::after and NOT_THE_SAME_ACCESSOR ───────────────────────────────

#[test]
fn spellings_after_renaming_kotlin_and_java_members() {
    let kt_src = r#"
class Model {
    var count: Int = 0
    var isOpen: Boolean = true
    @get:JvmName("readCustom") @set:JvmName("writeCustom") var custom: Int = 0
    @JvmName("customFn") fun work() {}
}
object Singleton
"#;
    let (kdb, kfile) = single_kotlin_sealed(kt_src);

    let sp_count = spellings_at(&kdb, kfile, kt_src, "count");
    for (spelled, site, new_name, expected) in [
        ("getCount", UseSite::Java, "total", Some("getTotal")),
        ("setCount", UseSite::Java, "total", Some("setTotal")),
        ("getCount", UseSite::Java, "isReady", Some("isReady")),
        ("setCount", UseSite::Java, "isReady", Some("setReady")),
        ("count", UseSite::Kotlin, "total", Some("total")),
        ("`count`", UseSite::KotlinProperty, "total", Some("total")),
    ] {
        assert_eq!(
            sp_count.after(spelled, site, new_name),
            Ok(expected.map(SmolStr::new))
        );
    }

    let sp_open = spellings_at(&kdb, kfile, kt_src, "isOpen");
    for (spelled, new_name, expected) in [
        ("isOpen", "closed", "getClosed"),
        ("setOpen", "closed", "setClosed"),
        ("isOpen", "isClosed", "isClosed"),
        ("setOpen", "isClosed", "setClosed"),
    ] {
        assert_eq!(
            sp_open.after(spelled, UseSite::Java, new_name),
            Ok(Some(SmolStr::new(expected)))
        );
    }

    // `@JvmName`-pinned spellings and `object`'s `INSTANCE` field stay unchanged (`Ok(None)`).
    let sp_custom = spellings_at(&kdb, kfile, kt_src, "custom");
    assert_eq!(
        sp_custom.after("readCustom", UseSite::Java, "other"),
        Ok(None)
    );
    assert_eq!(
        sp_custom.after("writeCustom", UseSite::Java, "other"),
        Ok(None)
    );
    assert_eq!(
        sp_custom.after("custom", UseSite::Kotlin, "other"),
        Ok(Some("other".into()))
    );

    let sp_work = spellings_at(&kdb, kfile, kt_src, "work");
    assert_eq!(sp_work.after("customFn", UseSite::Java, "run"), Ok(None));
    assert_eq!(
        sp_work.after("work", UseSite::Kotlin, "run"),
        Ok(Some("run".into()))
    );

    let sp_single = spellings_at(&kdb, kfile, kt_src, "Singleton");
    assert_eq!(
        sp_single.after("INSTANCE", UseSite::Java, "Renamed"),
        Ok(None)
    );
    assert_eq!(
        sp_single.after("Singleton", UseSite::Java, "Renamed"),
        Ok(Some("Renamed".into()))
    );

    // Java accessors used as Kotlin properties reject renames that change accessor kind.
    let java_src = r#"
class Bean {
    String getName() { return ""; }
    boolean isOpen() { return true; }
    Runnable getCallback() { return null; }
    void setOpen(boolean v) {}
    void compute() {}
}
"#;
    let (jdb, jfile) = single_java_sealed(java_src);
    assert!(!NOT_THE_SAME_ACCESSOR.is_empty());
    let err = Err(NOT_THE_SAME_ACCESSOR);

    for (decl, spelled, site, new_name, expected) in [
        (
            "getName",
            "name",
            UseSite::KotlinProperty,
            "getTitle",
            Ok(Some("title")),
        ),
        (
            "getName",
            "`name`",
            UseSite::KotlinProperty,
            "getTitle",
            Ok(Some("title")),
        ),
        (
            "getName",
            "name",
            UseSite::KotlinProperty,
            "isTitled",
            Ok(Some("isTitled")),
        ),
        (
            "getName",
            "name",
            UseSite::KotlinProperty,
            "fetchTitle",
            err,
        ),
        ("getName", "name", UseSite::KotlinProperty, "setTitle", err),
        (
            "getName",
            "getName",
            UseSite::Java,
            "fetchTitle",
            Ok(Some("fetchTitle")),
        ),
        (
            "getName",
            "getName",
            UseSite::Kotlin,
            "fetchTitle",
            Ok(Some("fetchTitle")),
        ),
        (
            "isOpen",
            "isOpen",
            UseSite::Kotlin,
            "checkOpen",
            Ok(Some("checkOpen")),
        ),
        (
            "isOpen",
            "isOpen",
            UseSite::KotlinProperty,
            "isClosed",
            Ok(Some("isClosed")),
        ),
        (
            "isOpen",
            "isOpen",
            UseSite::KotlinProperty,
            "getClosed",
            Ok(Some("closed")),
        ),
        (
            "isOpen",
            "isOpen",
            UseSite::KotlinProperty,
            "checkOpen",
            err,
        ),
        (
            "isOpen",
            "isOpen",
            UseSite::KotlinProperty,
            "setClosed",
            err,
        ),
        (
            "getCallback",
            "callback",
            UseSite::Kotlin,
            "getHandler",
            Ok(Some("handler")),
        ),
        ("getCallback", "callback", UseSite::Kotlin, "run", err),
        (
            "setOpen",
            "open",
            UseSite::KotlinProperty,
            "setShut",
            Ok(Some("shut")),
        ),
        (
            "setOpen",
            "isOpen",
            UseSite::KotlinProperty,
            "setShut",
            Ok(Some("isShut")),
        ),
        ("setOpen", "open", UseSite::KotlinProperty, "getShut", err),
        ("setOpen", "isOpen", UseSite::KotlinProperty, "update", err),
        (
            "setOpen",
            "setOpen",
            UseSite::Kotlin,
            "update",
            Ok(Some("update")),
        ),
        (
            "compute",
            "compute",
            UseSite::Kotlin,
            "run",
            Ok(Some("run")),
        ),
        (
            "compute",
            "other",
            UseSite::KotlinProperty,
            "run",
            Ok(Some("run")),
        ),
    ] {
        let sp = spellings_at(&jdb, jfile, java_src, decl);
        assert_eq!(
            sp.after(spelled, site, new_name),
            expected.map(|o| o.map(SmolStr::new)),
            "{decl}.after({spelled}, {site:?}, {new_name})"
        );
    }
}

// ── UseSite::of ──────────────────────────────────────────────────────────────

#[test]
fn use_site_of_classifies_java_and_kotlin_syntax_positions() {
    let java_src = r#"
import java.util.List;
@Deprecated
class Sample {
    int field;
    void run(Sample other) { int v = other.field; other.run(this); }
}
"#;
    let (jdb, jfile) = single_java_sealed(java_src);
    let jroot = full_root(jdb.db(), jfile);
    for needle in [
        "List",
        "Deprecated",
        "Sample",
        "field",
        "other.field",
        "run(",
    ] {
        let tok = token_at_offset(&jroot, offset_of(java_src, needle));
        assert_eq!(
            UseSite::of(&tok, Language::Java),
            UseSite::Java,
            "Java {needle:?}"
        );
    }

    let kt_src = r#"
package demo
import demo.Host
annotation class MyAnn
@MyAnn
class Host {
    val prop: Int = 1
    fun act(x: Int) {}
    fun demo(other: Host?, ref: Host) {
        val a = prop; act(prop)
        val b = ref.prop; val c = other?.prop
        act(1); ref.act(2); other?.act(3)
        val r1 = Host::act; val r2 = ::topFn
        val typed: Host = ref
    }
}
fun topFn() {}
"#;
    let (kdb, kfile) = single_kotlin_sealed(kt_src);
    let kroot = full_root(kdb.db(), kfile);
    for (needle, skip, expected) in [
        ("val a = prop", 8u32, UseSite::KotlinProperty),
        ("act(prop)", 4, UseSite::KotlinProperty),
        ("ref.prop", 4, UseSite::KotlinProperty),
        ("other?.prop", 7, UseSite::KotlinProperty),
        ("act(1)", 0, UseSite::Kotlin),
        ("ref.act(2)", 4, UseSite::Kotlin),
        ("other?.act(3)", 7, UseSite::Kotlin),
        ("Host::act", 6, UseSite::Kotlin),
        ("::topFn", 2, UseSite::Kotlin),
        ("import demo.Host", 12, UseSite::Kotlin),
        ("@MyAnn", 1, UseSite::Kotlin),
        ("val typed: Host", 11, UseSite::Kotlin),
        ("class Host", 6, UseSite::Kotlin),
        ("val prop: Int", 4, UseSite::Kotlin),
        ("fun act(", 4, UseSite::Kotlin),
    ] {
        let tok = token_at_offset(&kroot, offset_of(kt_src, needle) + TextSize::from(skip));
        assert_eq!(
            UseSite::of(&tok, Language::Kotlin),
            expected,
            "Kotlin {needle:?}"
        );
    }
}

// ── name_token (Use & Declaration) ───────────────────────────────────────────

#[test]
fn name_token_finds_exact_use_and_declaration_tokens() {
    let java_src = r#"
@interface Foo {}
class Holder {
    Holder m(Holder m) { return m; }
    Holder field;
    int[] arr = null;
    @Foo public Holder Holder() { return Holder(); }
    Holder foo() { return null; }
    void test(Holder a, Holder m) {
        a.m(m);
        a.<Holder>m(m);
        new Holder(m) { void Holder() {} };
        Holder x = a.field;
        Holder foo = foo();
    }
}
"#;
    let (jdb, jfile) = single_java_sealed(java_src);
    let jroot = full_root(jdb.db(), jfile);
    let sp_m = spellings_at(&jdb, jfile, java_src, "m(Holder");
    let sp_holder = spellings_at(&jdb, jfile, java_src, "Holder {");
    let sp_field = spellings_at(&jdb, jfile, java_src, "field;");
    let sp_arr = spellings_at(&jdb, jfile, java_src, "arr =");
    let foo_local = symbol_at(jdb.db(), jfile, offset_of(java_src, "foo = foo()")).expect("local");
    let sp_foo = Spellings::of(jdb.db(), &foo_local).expect("local spellings");

    let assert_at = |node: &SyntaxNode, sp: &Spellings, role: NameRole, expected: TextSize| {
        assert_eq!(
            name_token(node, sp, role)
                .expect("name_token")
                .text_range()
                .start(),
            expected
        );
    };

    let call1 = node_matching(&jroot, SyntaxKind::CALL_EXPR, "a.m(m)");
    assert_at(
        &call1,
        &sp_m,
        NameRole::Use,
        offset_of(java_src, "a.m(m)") + TextSize::from(2),
    );
    let call2 = node_matching(&jroot, SyntaxKind::CALL_EXPR, "a.<Holder>m(m)");
    assert_at(
        &call2,
        &sp_m,
        NameRole::Use,
        offset_of(java_src, "a.<Holder>m(m)") + TextSize::from(10),
    );
    assert_eq!(name_token(&call2, &sp_holder, NameRole::Use), None);

    let new_n = ancestor_at(
        &jroot,
        SyntaxKind::NEW_EXPR,
        offset_of(java_src, "new Holder"),
    );
    assert_at(
        &new_n,
        &sp_holder,
        NameRole::Use,
        offset_of(java_src, "new Holder") + TextSize::from(4),
    );
    let access = node_matching(&jroot, SyntaxKind::FIELD_ACCESS_EXPR, "a.field");
    assert_at(
        &access,
        &sp_field,
        NameRole::Use,
        offset_of(java_src, "a.field") + TextSize::from(2),
    );

    let method = ancestor_at(
        &jroot,
        SyntaxKind::METHOD_DECL,
        offset_of(java_src, "@Foo public"),
    );
    assert_at(
        &method,
        &sp_holder,
        NameRole::Declaration,
        offset_of(java_src, "Holder() {"),
    );
    let local = ancestor_at(
        &jroot,
        SyntaxKind::LOCAL_VAR_DECL,
        offset_of(java_src, "Holder foo ="),
    );
    assert_at(
        &local,
        &sp_foo,
        NameRole::Declaration,
        offset_of(java_src, "foo = foo()"),
    );
    let field = ancestor_at(
        &jroot,
        SyntaxKind::FIELD_DECL,
        offset_of(java_src, "int[] arr"),
    );
    assert_at(
        &field,
        &sp_arr,
        NameRole::Declaration,
        offset_of(java_src, "arr ="),
    );

    let kt_src = r#"
annotation class Ann
class K {
    fun <T> m(x: Int, block: () -> Unit) {}
    fun h() {}
    fun other() {}
    infix fun combine(other: K): K = other
    @Ann private fun K(): K = K()
    val `when`: Int = 1
    operator fun invoke() {}
    fun demo(a: K, m: Int, h: K, combine: K, x: Int) {
        a.m<K>(m) { m }
        a.m(m) lbl@ { m }
        h.other()
        h.h()
        combine combine combine
        val w = a.`when`
        val s1 = "${x}"; val s2 = "$x"
    }
}
"#;
    let (kdb, kfile) = single_kotlin_sealed(kt_src);
    let kroot = full_root(kdb.db(), kfile);
    let sp_kt_m = spellings_at(&kdb, kfile, kt_src, "m(x: Int");
    let sp_kt_h = spellings_at(&kdb, kfile, kt_src, "h() {}");
    let sp_combine = spellings_at(&kdb, kfile, kt_src, "combine(other");
    let sp_k = spellings_at(&kdb, kfile, kt_src, "K {");
    let sp_when = spellings_at(&kdb, kfile, kt_src, "`when`");
    let sp_invoke = spellings_at(&kdb, kfile, kt_src, "invoke()");

    let kcall1 = outermost_at(
        &kroot,
        SyntaxKind::KT_CALL_EXPR,
        offset_of(kt_src, "a.m<K>"),
    );
    assert_at(
        &kcall1,
        &sp_kt_m,
        NameRole::Use,
        offset_of(kt_src, "a.m<K>") + TextSize::from(2),
    );
    let kcall_lbl = outermost_at(
        &kroot,
        SyntaxKind::KT_CALL_EXPR,
        offset_of(kt_src, "a.m(m) lbl@"),
    );
    assert_at(
        &kcall_lbl,
        &sp_kt_m,
        NameRole::Use,
        offset_of(kt_src, "a.m(m) lbl@") + TextSize::from(2),
    );

    let kcall_other = node_matching(&kroot, SyntaxKind::KT_CALL_EXPR, "h.other()");
    assert_eq!(name_token(&kcall_other, &sp_kt_h, NameRole::Use), None);
    assert_eq!(name_token(&kcall_other, &sp_invoke, NameRole::Use), None);

    let kcall_hh = node_matching(&kroot, SyntaxKind::KT_CALL_EXPR, "h.h()");
    assert_at(
        &kcall_hh,
        &sp_kt_h,
        NameRole::Use,
        offset_of(kt_src, "h.h()") + TextSize::from(2),
    );

    let infix = node_matching(&kroot, SyntaxKind::KT_INFIX_EXPR, "combine combine combine");
    assert_at(
        &infix,
        &sp_combine,
        NameRole::Use,
        offset_of(kt_src, "combine combine combine") + TextSize::from(8),
    );

    let dot_when = node_matching(&kroot, SyntaxKind::KT_DOT_EXPR, "a.`when`");
    assert_eq!(
        name_token(&dot_when, &sp_when, NameRole::Use)
            .expect("when")
            .text(),
        "`when`"
    );

    let kfun = ancestor_at(
        &kroot,
        SyntaxKind::KT_FUN_DECL,
        offset_of(kt_src, "@Ann private"),
    );
    assert_at(
        &kfun,
        &sp_k,
        NameRole::Declaration,
        offset_of(kt_src, "K(): K"),
    );
    let kprop = ancestor_at(
        &kroot,
        SyntaxKind::KT_PROPERTY_DECL,
        offset_of(kt_src, "val `when`"),
    );
    assert_eq!(
        name_token(&kprop, &sp_when, NameRole::Declaration)
            .expect("prop")
            .text(),
        "`when`"
    );

    // Braced `${x}` is `KT_NAME_EXPR` (`IDENT`); short `$x` is `STRING_REF` -> `None`.
    let x_sym = symbol_at(kdb.db(), kfile, offset_of(kt_src, "x: Int")).expect("param x");
    let sp_x = Spellings::of(kdb.db(), &x_sym).expect("x spellings");
    let x_off = offset_of(kt_src, "${x}") + TextSize::from(2);
    let braced = ancestor_at(&kroot, SyntaxKind::KT_NAME_EXPR, x_off);
    assert_eq!(
        name_token(&braced, &sp_x, NameRole::Use)
            .expect("braced x")
            .text(),
        "x"
    );
    let short_tpl = ancestor_at(
        &kroot,
        SyntaxKind::KT_STRING_TEMPLATE_EXPR,
        offset_of(kt_src, "\"$x\""),
    );
    assert_eq!(name_token(&short_tpl, &sp_x, NameRole::Use), None);
}

// ── operator_functions, operator_use, use_token, is_operator_use ─────────────

#[test]
fn operator_functions_maps_all_operator_tokens_and_rejects_others() {
    use ConventionName as C;
    for (kind, expected) in [
        (SyntaxKind::PLUS, &[C::Plus, C::UnaryPlus][..]),
        (SyntaxKind::MINUS, &[C::Minus, C::UnaryMinus]),
        (SyntaxKind::STAR, &[C::Times]),
        (SyntaxKind::SLASH, &[C::Div]),
        (SyntaxKind::PERCENT, &[C::Rem, C::Mod]),
        (SyntaxKind::BANG, &[C::Not]),
        (SyntaxKind::PLUS_PLUS, &[C::Inc]),
        (SyntaxKind::MINUS_MINUS, &[C::Dec]),
        (SyntaxKind::RANGE, &[C::RangeTo]),
        (SyntaxKind::RANGE_UNTIL, &[C::RangeUntil]),
        (SyntaxKind::KT_IN_KW, &[C::Contains]),
        (SyntaxKind::LT, &[C::CompareTo]),
        (SyntaxKind::GT, &[C::CompareTo]),
        (SyntaxKind::LT_EQ, &[C::CompareTo]),
        (SyntaxKind::GT_EQ, &[C::CompareTo]),
        (SyntaxKind::L_BRACKET, &[C::Get, C::Set]),
        (SyntaxKind::PLUS_EQ, &[C::PlusAssign, C::Plus]),
        (SyntaxKind::MINUS_EQ, &[C::MinusAssign, C::Minus]),
        (SyntaxKind::STAR_EQ, &[C::TimesAssign, C::Times]),
        (SyntaxKind::SLASH_EQ, &[C::DivAssign, C::Div]),
        (
            SyntaxKind::PERCENT_EQ,
            &[C::RemAssign, C::ModAssign, C::Rem, C::Mod],
        ),
    ] {
        assert_eq!(operator_functions(kind), expected, "kind={kind:?}");
    }
    for non in [
        SyntaxKind::EQ_EQ,
        SyntaxKind::BANG_EQ,
        SyntaxKind::L_PAREN,
        SyntaxKind::EQ,
        SyntaxKind::AMP_AMP,
        SyntaxKind::PIPE_PIPE,
    ] {
        assert!(operator_functions(non).is_empty(), "non-op {non:?}");
    }
}

#[test]
fn operator_use_use_token_and_is_operator_use_cover_all_kotlin_operators() {
    let src = r#"
class Ops {
    operator fun plus(o: Ops): Ops = this; operator fun minus(o: Ops): Ops = this
    operator fun times(o: Ops): Ops = this; operator fun div(o: Ops): Ops = this
    operator fun rem(o: Ops): Ops = this; operator fun rangeTo(o: Ops): Ops = this
    operator fun rangeUntil(o: Ops): Ops = this; operator fun contains(o: Ops): Boolean = true
    operator fun compareTo(o: Ops): Int = 0
    operator fun plusAssign(o: Ops) {}; operator fun minusAssign(o: Ops) {}
    operator fun timesAssign(o: Ops) {}; operator fun divAssign(o: Ops) {}
    operator fun remAssign(o: Ops) {}
    operator fun unaryPlus(): Ops = this; operator fun unaryMinus(): Ops = this
    operator fun not(): Ops = this; operator fun inc(): Ops = this; operator fun dec(): Ops = this
    operator fun get(i: Int): Ops = this; operator fun set(i: Int, v: Ops) {}
    fun demo(a: Ops, b: Ops, plus: Ops) {
        var x = a
        val v1 = a + plus; val v2 = a - b; val v3 = a * b; val v4 = a / b; val v5 = a % b
        val v6 = a..b; val v7 = a..<b; val v8 = a in b; val v9 = a !in b
        val v10 = a < b; val v11 = a <= b; val v12 = a > b; val v13 = a >= b
        x += b; x -= b; x *= b; x /= b; x %= b
        val u1 = +a; val u2 = -a; val u3 = !a; val u4 = ++x; val u5 = --x
        val p1 = x++; val p2 = x--; val g1 = a[0]; a[0] = b
        when (a) { in b -> 1; else -> 0 }
        val explicit = a.plus(b)
    }
}
"#;
    let (db, file) = single_kotlin_sealed(src);
    let root = full_root(db.db(), file);

    for (snippet, kind, decl, expected_op) in [
        ("a + plus", SyntaxKind::KT_BINARY_EXPR, "plus(", "+"),
        ("a - b", SyntaxKind::KT_BINARY_EXPR, "minus(", "-"),
        ("a * b", SyntaxKind::KT_BINARY_EXPR, "times(", "*"),
        ("a / b", SyntaxKind::KT_BINARY_EXPR, "div(", "/"),
        ("a % b", SyntaxKind::KT_BINARY_EXPR, "rem(", "%"),
        ("a..b", SyntaxKind::KT_RANGE_EXPR, "rangeTo(", ".."),
        ("a..<b", SyntaxKind::KT_RANGE_EXPR, "rangeUntil(", "..<"),
        ("a in b", SyntaxKind::KT_IN_EXPR, "contains(", "in"),
        ("a !in b", SyntaxKind::KT_IN_EXPR, "contains(", "in"),
        ("a < b", SyntaxKind::KT_BINARY_EXPR, "compareTo(", "<"),
        ("a <= b", SyntaxKind::KT_BINARY_EXPR, "compareTo(", "<="),
        ("a > b", SyntaxKind::KT_BINARY_EXPR, "compareTo(", ">"),
        ("a >= b", SyntaxKind::KT_BINARY_EXPR, "compareTo(", ">="),
        (
            "x += b",
            SyntaxKind::KT_ASSIGNMENT_STMT,
            "plusAssign(",
            "+=",
        ),
        ("x += b", SyntaxKind::KT_ASSIGNMENT_STMT, "plus(", "+="),
        (
            "x -= b",
            SyntaxKind::KT_ASSIGNMENT_STMT,
            "minusAssign(",
            "-=",
        ),
        (
            "x *= b",
            SyntaxKind::KT_ASSIGNMENT_STMT,
            "timesAssign(",
            "*=",
        ),
        ("x /= b", SyntaxKind::KT_ASSIGNMENT_STMT, "divAssign(", "/="),
        ("x %= b", SyntaxKind::KT_ASSIGNMENT_STMT, "remAssign(", "%="),
        ("+a", SyntaxKind::KT_UNARY_EXPR, "unaryPlus(", "+"),
        ("-a", SyntaxKind::KT_UNARY_EXPR, "unaryMinus(", "-"),
        ("!a", SyntaxKind::KT_UNARY_EXPR, "not(", "!"),
        ("++x", SyntaxKind::KT_UNARY_EXPR, "inc(", "++"),
        ("--x", SyntaxKind::KT_UNARY_EXPR, "dec(", "--"),
        ("x++", SyntaxKind::KT_POSTFIX_EXPR, "inc(", "++"),
        ("x--", SyntaxKind::KT_POSTFIX_EXPR, "dec(", "--"),
        ("a[0]", SyntaxKind::KT_INDEX_EXPR, "get(", "["),
        ("in b", SyntaxKind::KT_WHEN_CONDITION, "contains(", "in"),
    ] {
        let node = node_matching(&root, kind, snippet);
        let sp = spellings_at(&db, file, src, decl);
        assert_eq!(name_token(&node, &sp, NameRole::Use), None, "{snippet:?}");
        let op_tok: SyntaxToken = operator_use(&node, &sp)
            .unwrap_or_else(|| panic!("expected operator_use for {snippet:?} / {decl:?}"));
        assert_eq!(op_tok.text(), expected_op, "{snippet:?}");
        assert!(is_operator_use(&op_tok), "{snippet:?}");
        let used = use_token(&node, &sp).expect("use_token");
        assert_eq!(used, UseToken::Operator(op_tok.clone()));
        assert_eq!(used.token(), &op_tok);
    }

    let set_idx = ancestor_at(&root, SyntaxKind::KT_INDEX_EXPR, offset_of(src, "a[0] = b"));
    let bracket = operator_use(&set_idx, &spellings_at(&db, file, src, "set(")).expect("set [");
    assert_eq!(bracket.text(), "[");
    assert!(is_operator_use(&bracket));

    let explicit = node_matching(&root, SyntaxKind::KT_CALL_EXPR, "a.plus(b)");
    let used = use_token(&explicit, &spellings_at(&db, file, src, "plus(")).expect("name use");
    assert!(matches!(used, UseToken::Name(_)));
    assert_eq!(used.token().text(), "plus");
}

#[test]
fn is_operator_use_and_operator_use_reject_non_operator_tokens() {
    let kt_src = r#"
annotation class Arr(val items: IntArray)
class Box<T> {
    operator fun plus(o: Box<T>): Box<T> = this
    operator fun invoke() {}
    operator fun component1() = 1
    operator fun component2() = 2
}
@Arr([1, 2])
fun check(a: Box<Int>, b: Box<Int>, c: Box<in Int>, xs: List<Int>, arr: IntArray, n: Box<Int>?) {
    var x = a; x = b
    val e1 = a == b; val e2 = a != b; val e3 = a === b; val e4 = a !== b
    val l1 = true && false; val l2 = true || false; val nn = n!!
    a(); val (p1, p2) = a; for (item in xs) {}; take(*arr)
}
fun take(vararg v: Int) {}
"#;
    let (kdb, kfile) = single_kotlin_sealed(kt_src);
    let kroot = full_root(kdb.db(), kfile);
    let plus_sp = spellings_at(&kdb, kfile, kt_src, "plus(");
    let eq_node = node_matching(&kroot, SyntaxKind::KT_BINARY_EXPR, "a == b");
    assert_eq!(operator_use(&eq_node, &plus_sp), None);
    assert_eq!(use_token(&eq_node, &plus_sp), None);

    for (snippet, off) in [
        ("Box<Int>", 3u32),
        ("Box<Int>", 7),
        ("@Arr([1, 2])", 5),
        ("x = b", 2),
        ("a == b", 2),
        ("a != b", 2),
        ("a === b", 2),
        ("a !== b", 2),
        ("true && false", 5),
        ("true || false", 5),
        ("n!!", 1),
        ("a()", 1),
        ("val (p1, p2)", 4),
        ("for (item in xs)", 10),
        ("Box<in Int>", 4),
        ("take(*arr)", 5),
    ] {
        let tok = token_at_offset(&kroot, offset_of(kt_src, snippet) + TextSize::from(off));
        assert!(
            !is_operator_use(&tok),
            "non-operator {:?} in {snippet:?}",
            tok.text()
        );
    }

    let java_src = r#"
class J {
    int plus(int x) { return x; }
    void f(int a, int b, int[] arr) {
        int s = a + b; int n = -a; a++; a += b; int e = arr[0];
    }
}
"#;
    let (jdb, jfile) = single_java_sealed(java_src);
    let jroot = full_root(jdb.db(), jfile);
    let jplus = spellings_at(&jdb, jfile, java_src, "plus(");
    let jbin = node_matching(&jroot, SyntaxKind::BINARY_EXPR, "a + b");
    assert_eq!(operator_use(&jbin, &jplus), None);
    for (snippet, off) in [
        ("a + b", 2u32),
        ("-a", 0),
        ("a++", 1),
        ("a += b", 2),
        ("arr[0]", 3),
    ] {
        let tok = token_at_offset(&jroot, offset_of(java_src, snippet) + TextSize::from(off));
        assert!(!is_operator_use(&tok), "Java operator {:?}", tok.text());
    }
}
