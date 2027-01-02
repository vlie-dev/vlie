// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`kotlin_callables`], [`kotlin_top_levels`], [`CallableLookup`],
//! [`CallableTarget`], [`KotlinCallable`], and visibility filtering.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::callables::{
    CallableLookup, CallableTarget, KotlinCallable, kotlin_callables, kotlin_top_levels,
};
use vlie_declaration_index::{TypeAliasLoc, resolve_type_id_from};
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, KotlincOptions,
    ModuleAssignments, SourceFile, TestDb,
};
use vlie_type_model::{
    InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind,
};

use crate::support::{
    attach_memory_fixture_jars, db_with_fixture_jars, memory_fixture_path, single_kotlin_sealed,
};

fn fixture_jar(name: &str) -> PathBuf {
    memory_fixture_path(name)
}

fn attach_jars(db: &mut TestDb, names: &[&str]) {
    attach_memory_fixture_jars(db, names);
}

fn compilation_id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

fn pkg_set(packages: &[&str]) -> FxHashSet<SmolStr> {
    packages.iter().map(|p| SmolStr::new(*p)).collect()
}

fn is_library(db: &dyn Db, callable: &KotlinCallable<'_>) -> bool {
    match callable.target {
        CallableTarget::Function(m) | CallableTarget::Property(m) => {
            m.owner.origin(db) == DeclOrigin::Bytecode
        }
        CallableTarget::TypeAlias(loc) => matches!(loc, TypeAliasLoc::Library { .. }),
    }
}

fn format_callable(db: &dyn Db, callable: &KotlinCallable<'_>) -> String {
    let kind = match callable.target {
        CallableTarget::Function(_) => "fn",
        CallableTarget::Property(_) => "prop",
        CallableTarget::TypeAlias(_) => "alias",
    };
    let ext = if callable.is_extension { " ext" } else { "" };
    let origin = if is_library(db, callable) { " lib" } else { "" };
    if callable.package.is_empty() {
        format!("{kind}{ext}{origin}:{}", callable.name)
    } else {
        format!("{kind}{ext}{origin}:{}.{}", callable.package, callable.name)
    }
}

fn described(db: &TestDb, file: SourceFile, lookup: CallableLookup<'_, '_>) -> Vec<String> {
    kotlin_callables(db.db(), file, lookup)
        .iter()
        .map(|c| format_callable(db.db(), c))
        .collect()
}

fn top_level_described(db: &TestDb, file: SourceFile, keep: &dyn Fn(&str) -> bool) -> Vec<String> {
    kotlin_top_levels(db.db(), file, keep)
        .iter()
        .map(|c| format_callable(db.db(), c))
        .collect()
}

fn property_type<'db>(db: &'db TestDb, file: SourceFile, name: &str) -> Type<'db> {
    let db_ref = db.db();
    let declared = vlie_item_tree::queries::item_tree(db_ref, file)
        .items
        .iter()
        .find_map(|item| match item {
            vlie_item_tree::Item::Property(p) if p.name.as_str() == name => p.type_ref.as_ref(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("property {name} with explicit type not found"));
    let imports = vlie_name_resolution::file_import_map(db_ref, file);
    vlie_inference_bodies::resolve_type_ref_with_owner(db_ref, &imports, declared, None)
}

fn class_applied<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    pkg: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    let base = resolve_type_id_from(db, file.file_id(db), pkg, name)
        .unwrap_or_else(|| panic!("class {pkg}.{name} not found"));
    let kind = TypeKind::Applied {
        base,
        args: Box::new([]),
        outer: None,
    };
    Type::new(db, kind, nullability)
}

// ── Java files receive no Kotlin callables ───────────────────────────────────

#[test]
fn java_file_sees_no_kotlin_callables_for_any_lookup_or_top_levels() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nfun top() {}\nval v = 1\nfun Int.ext() {}\ntypealias A = Int\n");
    let (java, _) = db.add_java("package p;\nclass Consumer {}\n");
    db.seal_workspace();
    attach_jars(&mut db, &["kotlin-callables.jar"]);

    let int_ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    let pkgs = pkg_set(&["p", "lib.calls"]);

    assert!(kotlin_callables(db.db(), java, CallableLookup::Name("top")).is_empty());
    assert!(kotlin_callables(db.db(), java, CallableLookup::Name("launch")).is_empty());
    assert!(kotlin_callables(db.db(), java, CallableLookup::Receiver(int_ty)).is_empty());
    let ext = CallableLookup::Extension {
        receiver: int_ty,
        name: "ext",
    };
    assert!(kotlin_callables(db.db(), java, ext).is_empty());
    assert!(kotlin_callables(db.db(), java, CallableLookup::Packages(&pkgs)).is_empty());
    assert!(kotlin_top_levels(db.db(), java, &|_| true).is_empty());
}

// ── Declaration kinds: functions, properties, extensions, operators, infix, aliases

#[test]
fn surfaces_all_top_level_kinds_and_excludes_class_members() {
    let source = "\
package demo
class Vec(val x: Int) {
    fun memberFun() {}
    val memberProp: Int = 0
}
fun plainFun() {}
suspend fun suspendFun() {}
inline fun inlineFun(f: () -> Unit) { f() }
val plainVal: Int = 1
var plainVar: Int = 2
fun Vec.extFun(): Int = x
val Vec.extVal: Int get() = x
operator fun Vec.plus(other: Vec): Vec = Vec(x + other.x)
infix fun Vec.dot(other: Vec): Int = x * other.x
typealias VecAlias = Vec
";
    let (db, file) = single_kotlin_sealed(source);

    for (name, expected) in [
        ("plainFun", "fn:demo.plainFun"),
        ("suspendFun", "fn:demo.suspendFun"),
        ("inlineFun", "fn:demo.inlineFun"),
        ("plainVal", "prop:demo.plainVal"),
        ("plainVar", "prop:demo.plainVar"),
        ("extFun", "fn ext:demo.extFun"),
        ("extVal", "prop ext:demo.extVal"),
        ("plus", "fn ext:demo.plus"),
        ("dot", "fn ext:demo.dot"),
        ("VecAlias", "alias:demo.VecAlias"),
    ] {
        assert_eq!(described(&db, file, CallableLookup::Name(name)), [expected]);
    }
    for absent in ["memberFun", "memberProp", "Vec"] {
        assert!(kotlin_callables(db.db(), file, CallableLookup::Name(absent)).is_empty());
    }

    let vec_ty = class_applied(db.db(), file, "demo", "Vec", Nullability::NotNull);
    assert_eq!(
        described(&db, file, CallableLookup::Receiver(vec_ty)),
        [
            "fn ext:demo.dot",
            "fn ext:demo.extFun",
            "prop ext:demo.extVal",
            "fn ext:demo.plus",
        ]
    );
}

// ── Visibility filtering: public, private, internal, friends, compilations ───

#[test]
fn multi_file_same_package_and_cross_package_private_and_public_visibility() {
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_kotlin(
        "\
package shared
public fun pubFn() {}
fun defaultPubFn() {}
private fun privFn() {}
private val privVal = 1
private typealias PrivAlias = Int
private fun Int.privExt() {}
fun Int.pubExt() {}
",
    );
    let (same_pkg_file, _) = db.add_kotlin("package shared\n");
    let (other_pkg_file, _) = db.add_kotlin("package other\n");
    db.seal_workspace();

    for name in [
        "pubFn",
        "defaultPubFn",
        "privFn",
        "privVal",
        "PrivAlias",
        "privExt",
        "pubExt",
    ] {
        assert_eq!(
            kotlin_callables(db.db(), decl_file, CallableLookup::Name(name)).len(),
            1,
            "declaring file should see {name}"
        );
    }

    for reader in [same_pkg_file, other_pkg_file] {
        assert_eq!(
            described(&db, reader, CallableLookup::Name("pubFn")),
            ["fn:shared.pubFn"]
        );
        assert_eq!(
            described(&db, reader, CallableLookup::Name("defaultPubFn")),
            ["fn:shared.defaultPubFn"]
        );
        for hidden in ["privFn", "privVal", "PrivAlias", "privExt"] {
            assert!(kotlin_callables(db.db(), reader, CallableLookup::Name(hidden)).is_empty());
        }
        let int_ty = Type::new_primitive(db.db(), PrimitiveType::Int);
        assert_eq!(
            described(&db, reader, CallableLookup::Receiver(int_ty)),
            ["fn ext:shared.pubExt"]
        );
        let pkgs = pkg_set(&["shared"]);
        assert_eq!(
            described(&db, reader, CallableLookup::Packages(&pkgs)),
            [
                "fn:shared.defaultPubFn",
                "fn ext:shared.pubExt",
                "fn:shared.pubFn"
            ]
        );
    }
}

#[test]
fn internal_visibility_across_same_module_friend_non_friend_and_friend_archive() {
    let mut db = TestDb::new();
    let (lib_a, lib_a_id) = db.add_kotlin(
        "\
package lib
internal fun modInternal() {}
internal val modProp = 1
internal typealias ModAlias = Int
internal fun Int.modExt() {}
fun modPublic() {}
",
    );
    let (lib_b, lib_b_id) = db.add_kotlin("package lib.sub\n");
    let (consumer, consumer_id) = db.add_kotlin("package app\n");
    let (friend, friend_id) = db.add_kotlin("package tests\n");
    let (isolated, isolated_id) = db.add_kotlin("package iso\n");
    db.seal_workspace();
    attach_jars(&mut db, &["stdlib-slice.jar", "kotlin-callables.jar"]);

    let lib_c = compilation_id("lib", "main");
    let app_c = compilation_id("app", "main");
    let friend_c = compilation_id("friend", "test");
    let iso_c = compilation_id("iso", "main");
    let callables_path = fixture_jar("kotlin-callables.jar");
    let stdlib_path = fixture_jar("stdlib-slice.jar");
    let both: Option<Arc<[PathBuf]>> =
        Some(Arc::from([stdlib_path.clone(), callables_path.clone()]));
    let mk_comp = |archives, depends_on, friend_compilations, friend_paths: Vec<PathBuf>| {
        let kotlinc = (!friend_paths.is_empty()).then(|| {
            Arc::new(KotlincOptions {
                friend_paths,
                ..KotlincOptions::default()
            })
        });
        Compilation {
            archives,
            depends_on,
            friend_compilations,
            kotlinc,
            ..Compilation::default()
        }
    };

    let compilations = BTreeMap::from([
        (lib_c.clone(), mk_comp(both.clone(), vec![], vec![], vec![])),
        (
            app_c.clone(),
            mk_comp(both.clone(), vec![lib_c.clone()], vec![], vec![]),
        ),
        (
            friend_c.clone(),
            mk_comp(
                both,
                vec![lib_c.clone()],
                vec![lib_c.clone()],
                vec![callables_path],
            ),
        ),
        (
            iso_c.clone(),
            mk_comp(Some(Arc::from([stdlib_path])), vec![], vec![], vec![]),
        ),
    ]);
    let file_map = BTreeMap::from([
        (lib_a_id, lib_c.clone()),
        (lib_b_id, lib_c),
        (consumer_id, app_c),
        (friend_id, friend_c),
        (isolated_id, iso_c),
    ]);
    let file_compilations = FileCompilations::new(db.db(), file_map, compilations);
    Db::set_file_compilations(db.db_mut(), file_compilations);

    let mod_map = BTreeMap::from([
        (lib_a_id, "lib".into()),
        (lib_b_id, "lib".into()),
        (consumer_id, "app".into()),
        (friend_id, "friend".into()),
        (isolated_id, "iso".into()),
    ]);
    let deps = BTreeMap::from([
        ("lib".into(), vec![]),
        ("app".into(), vec!["lib".into()]),
        ("friend".into(), vec!["lib".into()]),
        ("iso".into(), vec![]),
    ]);
    let module_assignments = ModuleAssignments::new(db.db(), mod_map, deps);
    db.db_mut().set_module_assignments(module_assignments);

    let probes = [
        "modInternal",
        "modProp",
        "ModAlias",
        "modExt",
        "modPublic",
        "launch",
        "internalLaunch",
        "HiddenNames",
    ];
    let sees = |file| {
        probes.map(|name| !kotlin_callables(db.db(), file, CallableLookup::Name(name)).is_empty())
    };

    assert_eq!(
        sees(lib_a),
        [true, true, true, true, true, true, false, false]
    );
    assert_eq!(
        sees(lib_b),
        [true, true, true, true, true, true, false, false]
    );
    assert_eq!(
        sees(consumer),
        [false, false, false, false, true, true, false, false]
    );
    assert_eq!(
        sees(friend),
        [true, true, true, true, true, true, true, true]
    );
    assert_eq!(sees(isolated), [false; 8]);
}

// ── CallableLookup::Name ─────────────────────────────────────────────────────

#[test]
fn lookup_by_name_spans_packages_libraries_and_fixture_jars() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_kotlin("package reader\n");
    db.add_kotlin("fun launch() {}\n");
    db.add_kotlin("package a.b\nfun launch(x: Int) {}\nfun launch(x: String) {}\n");
    db.add_kotlin("package c.d\nval version: Int = 1\ntypealias Names = String\n");
    db.seal_workspace();
    attach_jars(&mut db, &["stdlib-slice.jar", "kotlin-callables.jar"]);

    assert_eq!(
        described(&db, reader, CallableLookup::Name("launch")),
        [
            "fn:launch",
            "fn:a.b.launch",
            "fn:a.b.launch",
            "fn lib:lib.calls.launch",
        ]
    );
    let raw = kotlin_callables(db.db(), reader, CallableLookup::Name("launch"));
    assert_ne!(raw[1].target, raw[2].target);
    assert_eq!(
        described(&db, reader, CallableLookup::Name("version")),
        ["prop:c.d.version", "prop lib:lib.calls.version"]
    );
    assert_eq!(
        described(&db, reader, CallableLookup::Name("Names")),
        ["alias:c.d.Names", "alias lib:lib.calls.Names"]
    );
    for miss in ["Launch", "laun", "", "doesNotExist"] {
        assert!(kotlin_callables(db.db(), reader, CallableLookup::Name(miss)).is_empty());
    }

    // Class-only fixture JARs via `db_with_fixture_jars` do not emit spurious callables.
    let (fdb, ffile) = db_with_fixture_jars(
        "package app\nfun localHelper() {}\nval localProp = 1\n",
        true,
    );
    assert_eq!(
        described(&fdb, ffile, CallableLookup::Name("localHelper")),
        ["fn:app.localHelper"]
    );
    assert_eq!(
        described(&fdb, ffile, CallableLookup::Name("localProp")),
        ["prop:app.localProp"]
    );
    assert!(kotlin_callables(fdb.db(), ffile, CallableLookup::Name("DataPoint")).is_empty());
    assert!(kotlin_callables(fdb.db(), ffile, CallableLookup::Name("Box")).is_empty());
}

// ── CallableLookup::Receiver and CallableLookup::Extension ───────────────────

#[test]
fn lookup_by_receiver_walks_hierarchy_primitives_functions_and_error() {
    let mut db = TestDb::new();
    let source = "\
package r
interface GrandIface
interface SubIface : GrandIface
open class Base
class Derived : Base(), SubIface
class Unrelated
class Box<T : Base>
val text: String = \"\"
val action: () -> Int = TODO()
val suspended: suspend () -> Int = TODO()
val recvAction: String.(Int) -> Unit = TODO()
fun Derived.onDerived() {}
val Derived.derivedProp: Int get() = 0
fun Base.onBase() {}
fun SubIface.onSubIface() {}
fun GrandIface.onGrandIface() {}
fun Unrelated.onUnrelated() {}
fun Int.onInt() {}
fun Number.onNumber() {}
fun Comparable<*>.onComparable() {}
fun Unit.onUnit() {}
fun IntArray.onIntArray() {}
fun (() -> Int).onFn0() {}
fun (String.(Int) -> Unit).onFn2() {}
fun Any.onAny() {}
fun <T> T.onGeneric() {}
";
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    attach_jars(&mut db, &["stdlib-slice.jar", "kotlin-callables.jar"]);

    let any_tail = [
        "fn ext:r.onAny",
        "fn ext:r.onGeneric",
        "fn ext lib:lib.calls.also2",
        "fn ext lib:lib.calls.clampTo",
        "fn ext lib:lib.calls.describe",
    ];
    let with_any = |head: &[&str]| -> Vec<String> {
        head.iter()
            .chain(&any_tail)
            .map(|s| String::from(*s))
            .collect()
    };
    let on = |ty| -> Vec<String> {
        described(&db, file, CallableLookup::Receiver(ty))
            .into_iter()
            .filter(|s| !s.contains(":kotlin."))
            .collect()
    };

    // Class + superclass + interfaces + Any fallback (NotNull and Nullable alike).
    let derived = class_applied(db.db(), file, "r", "Derived", Nullability::NotNull);
    let derived_expected = with_any(&[
        "prop ext:r.derivedProp",
        "fn ext:r.onDerived",
        "fn ext:r.onBase",
        "fn ext:r.onSubIface",
        "fn ext:r.onGrandIface",
    ]);
    assert_eq!(on(derived), derived_expected);
    let nullable_derived = class_applied(db.db(), file, "r", "Derived", Nullability::Nullable);
    assert_eq!(on(nullable_derived), derived_expected);

    let unrelated = class_applied(db.db(), file, "r", "Unrelated", Nullability::NotNull);
    assert_eq!(on(unrelated), with_any(&["fn ext:r.onUnrelated"]));

    // Primitives, IntegerLiteral, Unit, IntArray, String, function types, and TypeParam.
    let int_expected = with_any(&[
        "fn ext:r.onInt",
        "fn ext lib:lib.calls.partTwo",
        "fn ext:r.onNumber",
        "fn ext:r.onComparable",
    ]);
    assert_eq!(
        on(Type::new_primitive(db.db(), PrimitiveType::Int)),
        int_expected
    );
    let int_lit = Type::new(
        db.db(),
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(7),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    assert_eq!(on(int_lit), int_expected);
    assert_eq!(on(Type::new_unit(db.db())), with_any(&["fn ext:r.onUnit"]));

    let int_arr = Type::new(
        db.db(),
        TypeKind::Array(Type::new_primitive(db.db(), PrimitiveType::Int)),
        Nullability::NotNull,
    );
    assert_eq!(
        on(int_arr),
        with_any(&["fn ext:r.onIntArray", "fn ext lib:lib.calls.total"])
    );
    assert_eq!(
        on(property_type(&db, file, "text")),
        with_any(&[
            "prop ext lib:lib.calls.head",
            "fn ext lib:lib.calls.orDash",
            "fn ext lib:lib.calls.shout",
            "fn ext:r.onComparable",
        ])
    );
    assert_eq!(
        on(property_type(&db, file, "action")),
        with_any(&["fn ext:r.onFn0", "fn ext lib:lib.calls.twice"])
    );
    assert_eq!(
        on(property_type(&db, file, "suspended")),
        with_any(&["fn ext lib:lib.calls.begin"])
    );
    assert_eq!(
        on(property_type(&db, file, "recvAction")),
        with_any(&["fn ext:r.onFn2"])
    );

    let box_tid = resolve_type_id_from(db.db(), file.file_id(db.db()), "r", "Box").unwrap();
    let t_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(on(t_param), with_any(&["fn ext:r.onBase"]));

    // TypeKind::Error returns empty; Never and InferVar still reach Any extensions.
    let err = CallableLookup::Receiver(Type::new_error(db.db()));
    assert!(kotlin_callables(db.db(), file, err).is_empty());
    assert_eq!(
        on(Type::new_never(db.db(), Nullability::NotNull)),
        with_any(&[])
    );
    let iv = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(9),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    assert_eq!(on(iv), with_any(&[]));
}

#[test]
fn lookup_by_extension_combines_receiver_hierarchy_and_exact_name() {
    let mut db = TestDb::new();
    let source = "\
package e
open class Base
class Sub : Base()
class Other
val s: String = \"\"
fun tag() {}
fun Base.tag() {}
fun Sub.tag() {}
fun Other.tag() {}
fun <T> T.tag() {}
fun Base.onlyOnBase() {}
";
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    attach_jars(&mut db, &["stdlib-slice.jar", "kotlin-callables.jar"]);

    let sub = class_applied(db.db(), file, "e", "Sub", Nullability::NotNull);
    let other = class_applied(db.db(), file, "e", "Other", Nullability::NotNull);
    let string_ty = property_type(&db, file, "s");

    let ext = |receiver, name| CallableLookup::Extension { receiver, name };
    let sub_tags = kotlin_callables(db.db(), file, ext(sub, "tag"));
    assert_eq!(sub_tags.len(), 3, "{sub_tags:?}");
    assert!(sub_tags.iter().all(|c| c.is_extension && c.name == "tag"));

    let other_tags = kotlin_callables(db.db(), file, ext(other, "tag"));
    assert_eq!(other_tags.len(), 2, "{other_tags:?}");

    assert_eq!(
        described(&db, file, ext(sub, "onlyOnBase")),
        ["fn ext:e.onlyOnBase"]
    );
    assert!(kotlin_callables(db.db(), file, ext(other, "onlyOnBase")).is_empty());
    assert_eq!(
        described(&db, file, ext(string_ty, "shout")),
        ["fn ext lib:lib.calls.shout"]
    );
    assert_eq!(
        described(&db, file, ext(sub, "also2")),
        ["fn ext lib:lib.calls.also2"]
    );
    assert!(kotlin_callables(db.db(), file, ext(Type::new_error(db.db()), "tag")).is_empty());
}

// ── CallableLookup::Packages, kotlin_top_levels, and incremental edits ───────

#[test]
fn lookup_by_packages_filters_root_and_named_packages_from_source_and_archives() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_kotlin("package reader\n");
    db.add_kotlin("fun rootFn() {}\nval rootVal = 1\nfun Int.rootExt() {}\n");
    db.add_kotlin("package alpha\nfun alphaFn() {}\nprivate fun hiddenAlpha() {}\n");
    db.add_kotlin("package beta\nval betaVal = 2\n");
    db.seal_workspace();
    attach_jars(&mut db, &["kotlin-callables.jar"]);

    assert!(kotlin_callables(db.db(), reader, CallableLookup::Packages(&pkg_set(&[]))).is_empty());
    assert!(
        kotlin_callables(
            db.db(),
            reader,
            CallableLookup::Packages(&pkg_set(&["nope"]))
        )
        .is_empty()
    );
    assert_eq!(
        described(&db, reader, CallableLookup::Packages(&pkg_set(&[""]))),
        ["fn ext:rootExt", "fn:rootFn", "prop:rootVal"]
    );
    assert_eq!(
        described(&db, reader, CallableLookup::Packages(&pkg_set(&["alpha"]))),
        ["fn:alpha.alphaFn"]
    );

    let multi = pkg_set(&["beta", "", "alpha", "lib.calls"]);
    let combined = described(&db, reader, CallableLookup::Packages(&multi));
    assert_eq!(
        &combined[..5],
        [
            "fn ext:rootExt",
            "fn:rootFn",
            "prop:rootVal",
            "fn:alpha.alphaFn",
            "prop:beta.betaVal"
        ]
    );
    for present in [
        "fn lib:lib.calls.launch",
        "prop lib:lib.calls.version",
        "fn ext lib:lib.calls.shout",
    ] {
        assert!(combined.iter().any(|s| s == present), "missing {present}");
    }
    assert!(
        combined
            .iter()
            .all(|s| !s.contains("internalLaunch") && !s.contains("HiddenNames"))
    );
}

#[test]
fn kotlin_top_levels_excludes_extensions_and_reflects_incremental_edits() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_kotlin("package reader\n");
    let (root_file, _) = db.add_kotlin(
        "\
fun rootTop() {}
fun rootTop(n: Int) {}
val rootProp = 1
typealias RootAlias = Int
fun Int.rootExt() {}
val String.rootExtProp: Int get() = 0
",
    );
    let (pkg_file, _) = db.add_kotlin(
        "package pkg.one\nfun pkgTop() {}\nprivate fun pkgPrivate() {}\nfun Int.pkgExt() {}\n",
    );
    db.seal_workspace();
    attach_jars(&mut db, &["kotlin-callables.jar"]);

    assert!(kotlin_top_levels(db.db(), reader, &|_| false).is_empty());
    assert_eq!(
        top_level_described(&db, reader, &|n| n.starts_with("root") || n == "RootAlias"),
        [
            "prop:rootProp",
            "fn:rootTop",
            "fn:rootTop",
            "alias:RootAlias"
        ]
    );

    let all = kotlin_top_levels(db.db(), reader, &|_| true);
    assert!(all.iter().all(|c| !c.is_extension), "{all:?}");
    let names: Vec<String> = all.iter().map(|c| format_callable(db.db(), c)).collect();
    for present in [
        "fn:pkg.one.pkgTop",
        "fn lib:lib.calls.launch",
        "prop lib:lib.calls.version",
        "alias lib:lib.calls.Names",
    ] {
        assert!(names.iter().any(|s| s == present), "missing {present}");
    }
    for excluded in [
        "pkgPrivate",
        "rootExt",
        "rootExtProp",
        "pkgExt",
        "shout",
        "head",
        "also2",
        "internalLaunch",
    ] {
        assert!(
            names.iter().all(|s| !s.contains(excluded)),
            "unexpected {excluded}"
        );
    }

    // Incremental edits: add, rename, remove, convert to extension, and narrow visibility.
    db.set_file_text(root_file, "");
    db.set_file_text(
        pkg_file,
        "package pkg.one\nfun added() {}\nfun pkgTop() {}\ntypealias AddedAlias = Int\n",
    );
    assert_eq!(
        top_level_described(&db, reader, &|n| n.starts_with("added")
            || n.starts_with("pkg")
            || n == "AddedAlias"),
        [
            "fn:pkg.one.added",
            "fn:pkg.one.pkgTop",
            "alias:pkg.one.AddedAlias"
        ]
    );

    db.set_file_text(
        pkg_file,
        "package pkg.one\nfun renamedTop() {}\nfun Int.added() {}\n",
    );
    assert!(kotlin_callables(db.db(), reader, CallableLookup::Name("pkgTop")).is_empty());
    assert_eq!(
        top_level_described(&db, reader, &|n| n == "renamedTop" || n == "added"),
        ["fn:pkg.one.renamedTop"]
    );
    let ext = CallableLookup::Extension {
        receiver: Type::new_primitive(db.db(), PrimitiveType::Int),
        name: "added",
    };
    assert_eq!(described(&db, reader, ext), ["fn ext:pkg.one.added"]);

    db.set_file_text(pkg_file, "package pkg.one\nprivate fun renamedTop() {}\n");
    assert!(top_level_described(&db, reader, &|n| n == "renamedTop").is_empty());
    assert_eq!(
        top_level_described(&db, pkg_file, &|n| n == "renamedTop"),
        ["fn:pkg.one.renamedTop"]
    );
}
