// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::navigation::qualified`.

use smol_str::SmolStr;
use vlie_analysis_symbols::callables::CallableTarget;
use vlie_analysis_symbols::navigation::{
    alias_class, alias_symbol, annotation_name, callable_symbol, def_name, directive_names,
    directive_type_names, enclosing_class_path, import_ending_at, imported_callables,
    imported_class_members, imported_member, imported_nested_alias, imported_top_level,
    in_annotation, is_name_reference, is_qualified_name, is_type_arguments, name_of, name_segments,
    qualified_symbol, resolve_segments, symbol_at, symbol_view, view_of,
};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, Language, SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    db_with_fixture_jars, full_root, nth_offset, offset_of, single_java_sealed,
    single_kotlin_sealed, token_at_needle, token_at_offset,
};

fn test_db_with_fixtures(src: &str, kotlin: bool) -> (TestDb, SourceFile) {
    db_with_fixture_jars(src, kotlin)
}

fn import_qualifier_tokens(db: &dyn Db, sf: SourceFile) -> Vec<SyntaxToken> {
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db, sf)
            .green()
            .clone(),
    );
    let import = root
        .descendants()
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
            )
        })
        .expect("fixture should contain an import directive");
    let segments = name_segments(&import);
    segments[..segments.len() - 1].to_vec()
}

/// The members that `import`, of a class, brings into a file that is
/// Kotlin or else Java.
fn library_members(import: &str, kotlin: bool) -> Vec<&'static str> {
    let (db, file) = test_db_with_fixtures(import, kotlin);
    let db = db.db();
    let qualifier = import_qualifier_tokens(db, file);
    let name = import
        .trim_end_matches(['\n', ';'])
        .rsplit('.')
        .next()
        .unwrap();
    imported_class_members(db, file, &qualifier, name)
        .iter()
        .map(|member| match member {
            DefKind::Function(_) => "function",
            DefKind::Property(_) => "property",
            DefKind::Field(_) => "field",
            _ => "other",
        })
        .collect()
}

/// A Kotlin import of a compiled object's member reads the metadata, so
/// it finds no getter and no `$default` bridge. A Java static import
/// reads the JVM's members.
#[test]
fn an_import_names_the_members_of_a_compiled_class_that_take_no_instance() {
    for (import, kotlin, members) in [
        (
            "lib13.Greeter.Companion.DEFAULT_NAME",
            true,
            &["property"][..],
        ),
        ("lib13.Greeter.Companion.create", true, &["function"]),
        ("lib13.Greeter.Companion.getDEFAULT_NAME", true, &[]),
        ("lib13.Greeter.Companion.create$default", true, &[]),
        (
            "lib.overloads.VisibleOverloads.pick",
            true,
            &["function"; 2],
        ),
        ("com.example.Consts.I", true, &["field"]),
        ("lib13.Greeter.Companion", false, &["field"]),
        (
            "lib.overloads.VisibleOverloads.pick",
            false,
            &["function"; 2],
        ),
        ("com.example.Consts.I", false, &["field"]),
    ] {
        let text = if kotlin {
            format!("import {import}\n")
        } else {
            format!("import static {import};\n")
        };
        assert_eq!(library_members(&text, kotlin), members, "{text}");
    }
}

/// JLS 7.5.3: a static import names no instance member, and a Kotlin
/// import of a class that is no object does neither.
#[test]
fn an_import_names_no_instance_member_of_a_compiled_class() {
    for (import, kotlin) in [
        ("com.example.DataPoint.x", true),
        ("com.example.DataPoint.copy", true),
        ("com.example.Animal.getName", true),
        ("com.example.DataPoint.getX", false),
        ("com.example.Animal.getName", false),
    ] {
        let text = if kotlin {
            format!("import {import}\n")
        } else {
            format!("import static {import};\n")
        };
        assert!(library_members(&text, kotlin).is_empty(), "{text}");
    }
}

/// Before a dot, a Kotlin type parameter hides neither the package nor
/// the class of its name, in a class header, a class body or a function.
#[test]
fn a_kotlin_type_parameter_hides_no_name_before_a_dot() {
    let library = "package p\nopen class Base\nopen class Helper { open class Inner }\n";
    let text = "package q\nimport p.Helper\n\
                    class A<p> : p.Base()\n\
                    class B<Helper> : Helper.Inner() { val x: Helper.Inner? = null }\n\
                    class C<p, Helper>(val y: p.Helper) { val z: Helper? = null }\n\
                    fun <p, Helper> f(a: p.Base, b: Helper.Inner) {}\n";
    let mut db = TestDb::new();
    let (declared, _) = db.add_kotlin(library);
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let db = db.db();
    let class = |name: &str| {
        let at = library.find(&format!("class {name}")).unwrap() + "class ".len();
        symbol_at(db, declared, u32::try_from(at).unwrap().into())
    };
    let mut checked = 0;
    for (written, expected) in [("p.Base", "Base"), ("Helper.Inner", "Inner")] {
        for (at, _) in text.match_indices(written) {
            let (qualifier, _) = written.split_once('.').unwrap();
            let symbol = |at: usize| symbol_at(db, file, u32::try_from(at).unwrap().into());
            assert!(symbol(at + qualifier.len() + 1) == class(expected), "{at}");
            match symbol(at) {
                Some(DefKind::Package(name)) => assert_eq!(name.text(db), "p"),
                found => assert!(found.is_some() && found == class(qualifier), "{at}"),
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
    // The whole name `Helper` is the type parameter.
    let whole = text.find("Helper? = null").unwrap();
    let found = symbol_at(db, file, u32::try_from(whole).unwrap().into());
    assert!(matches!(found, Some(DefKind::TypeParam { index: 1, .. })));
}

#[test]
fn quoted_package_tracks_callable_and_type_edits_in_both_languages() {
    let mut fixture = TestDb::new();
    let (library, _) = fixture.add_kotlin("package p.`in`\nfun run() {}");
    let (kotlin, _) = fixture.add_kotlin("import p.`in`.run\n");
    let (java, _) = fixture.add_java("import p.in.Box;");
    fixture.seal_workspace();
    let package = |db: &dyn Db, file: SourceFile| {
        let prefix = import_qualifier_tokens(db, file);
        let kind = if file.language(db).is_kotlin() {
            SyntaxKind::KT_IMPORT_DIRECTIVE
        } else {
            SyntaxKind::IMPORT_DECL
        };
        match qualified_symbol(db, file, kind, &prefix, &[]) {
            Some(DefKind::Package(name)) => Some(name.text(db)),
            _ => None,
        }
    };
    assert_eq!(package(fixture.db(), kotlin).as_deref(), Some("p.in"));
    // A function emits a JVM file facade. A type alias alone does not.
    assert_eq!(package(fixture.db(), java).as_deref(), Some("p.in"));
    fixture.set_file_text(library, "package p.`in`\ntypealias Box = String");
    assert_eq!(package(fixture.db(), kotlin).as_deref(), Some("p.in"));
    assert_eq!(package(fixture.db(), java), None);
    fixture.set_file_text(library, "package p.`in`\nclass Box");
    assert_eq!(package(fixture.db(), java).as_deref(), Some("p.in"));
    assert_eq!(package(fixture.db(), kotlin), package(fixture.db(), java));
    fixture.set_file_text(library, "package other\nclass Box");
    assert_eq!(package(fixture.db(), kotlin), None);
    assert_eq!(package(fixture.db(), java), None);
}

#[test]
fn enclosing_class_path_strips_backticks_and_names_unnamed_companion() {
    let (db, file) = TestDb::single_kotlin("class `in` { companion object { val x = 1 } }\n");
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let x_tok = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == "x")
        .expect("x token");
    assert_eq!(enclosing_class_path(&x_tok), ["in", "Companion"]);
}

fn texts(tokens: Vec<SyntaxToken>) -> Vec<String> {
    tokens.into_iter().map(|t| t.text().to_owned()).collect()
}

#[test]
fn syntax_kind_predicates_match_qualified_names_name_references_and_type_args() {
    for kind in [
        SyntaxKind::CLASS_TYPE,
        SyntaxKind::KT_USER_TYPE,
        SyntaxKind::IMPORT_DECL,
        SyntaxKind::KT_IMPORT_DIRECTIVE,
    ] {
        assert!(is_name_reference(kind) && is_qualified_name(kind));
    }
    for kind in [SyntaxKind::PACKAGE_DECL, SyntaxKind::KT_PACKAGE_DIRECTIVE] {
        assert!(!is_name_reference(kind) && is_qualified_name(kind));
    }
    for kind in [SyntaxKind::TYPE_ARG_LIST, SyntaxKind::KT_TYPE_ARG_LIST] {
        assert!(is_type_arguments(kind) && !is_qualified_name(kind) && !is_name_reference(kind));
    }
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::NAME_REF,
        SyntaxKind::KT_NAME_REF,
        SyntaxKind::IDENT,
    ] {
        assert!(!is_name_reference(kind) && !is_qualified_name(kind) && !is_type_arguments(kind));
    }
}

#[test]
fn name_segments_and_name_of_skip_type_args_and_exclude_kotlin_import_alias() {
    let java_src = "import static a.b.Util.run;\nclass C { a.b.Outer<String, Map<Integer, Foo>>.Inner<Bar> f; }\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let root_j = full_root(db_j.db(), file_j);
    let import_j = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::IMPORT_DECL)
        .expect("imp");
    assert_eq!(texts(name_segments(&import_j)), ["a", "b", "Util", "run"]);
    let class_type = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_TYPE)
        .expect("ty");
    assert_eq!(
        texts(name_segments(&class_type)),
        ["a", "b", "Outer", "Inner"]
    );

    let kt_src = "import p.q.Target as Renamed\n@[Alpha Beta]\nclass K { val f: p.q.Outer<Int>.Inner<Boolean>? = null }\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let root_k = full_root(db_k.db(), file_k);
    let import_k = root_k
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        .expect("imp");
    assert_eq!(texts(name_segments(&import_k)), ["p", "q", "Target"]);
    let user_type = root_k
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_USER_TYPE)
        .expect("ty");
    assert_eq!(
        texts(name_segments(&user_type)),
        ["p", "q", "Outer", "Inner"]
    );

    let anno_entries: Vec<String> = root_k
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        .flat_map(|e| annotation_name(&e))
        .map(|t| t.text().to_owned())
        .collect();
    assert_eq!(anno_entries, ["Alpha", "Beta"]);

    let beta_ref = root_k
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_NAME_REF && n.text().to_string().trim() == "Beta")
        .expect("Beta KT_NAME_REF");
    assert_eq!(
        name_of(&beta_ref).map(|t| t.text().to_owned()).as_deref(),
        Some("Beta")
    );
    assert!(name_of(&root_k).is_none());
}

#[test]
fn in_annotation_and_annotation_name_resolve_java_and_kotlin_qualified_annotations() {
    let anno_def = "package p.sub;\npublic @interface Tag { int count(); }\npublic @interface Single { int value(); }\n";
    let java_user = "class Host { static final int K = 1; @p.sub.Tag(count = 2) @p.sub.Single(K) void f() {} }\n";
    let kt_anno = "package p.sub\nannotation class KTag(val label: Int)\n";
    let kt_user = "@p.sub.KTag(label = 1)\n@p.sub.Tag(count = 2)\nclass KHost\n";

    let mut db = TestDb::new();
    let (anno_file, _) = db.add_java(anno_def);
    let (java_file, _) = db.add_java(java_user);
    let (kt_anno_file, _) = db.add_kotlin(kt_anno);
    let (kt_file, _) = db.add_kotlin(kt_user);
    db.seal_workspace();
    let db = db.db();

    let tag_sym = symbol_at(db, anno_file, offset_of(anno_def, "Tag {")).expect("Tag");
    let count_sym = symbol_at(db, anno_file, offset_of(anno_def, "count()")).expect("count");
    let ktag_sym = symbol_at(db, kt_anno_file, offset_of(kt_anno, "KTag(")).expect("KTag");
    let label_sym = symbol_at(db, kt_anno_file, offset_of(kt_anno, "label:")).expect("label");

    let java_root = full_root(db, java_file);
    let tag_node = java_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ANNOTATION)
        .expect("Tag");
    let segs = annotation_name(&tag_node);
    assert_eq!(texts(segs.clone()), ["p", "sub", "Tag"]);
    assert!(
        matches!(in_annotation(db, java_file, &segs[0]), Some(DefKind::Package(n)) if n.text(db) == "p")
    );
    assert!(
        matches!(in_annotation(db, java_file, &segs[1]), Some(DefKind::Package(n)) if n.text(db) == "p.sub")
    );
    assert!(in_annotation(db, java_file, &segs[2]) == Some(tag_sym));
    assert!(
        in_annotation(
            db,
            java_file,
            &token_at_needle(db, java_file, java_user, "count =")
        ) == Some(count_sym)
    );
    assert!(
        in_annotation(
            db,
            java_file,
            &token_at_offset(&java_root, nth_offset(java_user, "K", 1))
        )
        .is_none()
    );

    let kt_root = full_root(db, kt_file);
    let entries: Vec<_> = kt_root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        .collect();
    assert_eq!(entries.len(), 2);
    let k_segs = annotation_name(&entries[0]);
    assert_eq!(texts(k_segs.clone()), ["p", "sub", "KTag"]);
    assert!(in_annotation(db, kt_file, &k_segs[2]) == Some(ktag_sym));
    assert!(
        in_annotation(
            db,
            kt_file,
            &token_at_needle(db, kt_file, kt_user, "label =")
        ) == Some(label_sym)
    );
    assert!(
        in_annotation(
            db,
            kt_file,
            &token_at_needle(db, kt_file, kt_user, "count =")
        ) == Some(count_sym)
    );
    assert!(in_annotation(db, kt_file, &token_at_needle(db, kt_file, kt_user, "KHost")).is_none());
}

#[test]
fn import_ending_at_matches_only_final_imported_segment() {
    let java_src = "import p.q.Foo;\nimport static p.q.Util.bar;\nimport p.q.*;\nclass C {}\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let root_j = full_root(db_j.db(), file_j);

    assert!(import_ending_at(&token_at_needle(db_j.db(), file_j, java_src, "p.q.Foo")).is_none());
    assert!(import_ending_at(&token_at_needle(db_j.db(), file_j, java_src, "Util.bar")).is_none());
    assert_eq!(
        texts(import_ending_at(&token_at_needle(db_j.db(), file_j, java_src, "Foo")).expect("Foo")),
        ["p", "q", "Foo"]
    );
    assert_eq!(
        texts(import_ending_at(&token_at_needle(db_j.db(), file_j, java_src, "bar")).expect("bar")),
        ["p", "q", "Util", "bar"]
    );
    assert!(import_ending_at(&token_at_offset(&root_j, offset_of(java_src, "C {}"))).is_none());

    let kt_src = "import p.q.Foo as Alias\nclass K\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    assert_eq!(
        texts(
            import_ending_at(&token_at_needle(db_k.db(), file_k, kt_src, "Foo")).expect("kt Foo")
        ),
        ["p", "q", "Foo"]
    );
    assert!(import_ending_at(&token_at_needle(db_k.db(), file_k, kt_src, "Alias")).is_none());
}

#[test]
fn java_static_and_non_static_imports_for_imported_callables_and_imported_member() {
    let util_src = "\
package p;
public class Util {
    public static void run() {}
    public static void run(int x) {}
    public static final int NUM = 1;
    public void instanceOnly() {}
}
";
    let consumer_src = "\
import static p.Util.run;
import static p.Util.NUM;
import static p.Util.instanceOnly;
import p.Util.run;
class Consumer {}
";
    let kt_host = "package k\nobject KtObj { @JvmStatic var prop: Int = 1 }\n";
    let java_kt_import = "import static k.KtObj.getProp;\nclass UseKt {}\n";

    let mut db = TestDb::new();
    let (_, _) = db.add_java(util_src);
    let (consumer, _) = db.add_java(consumer_src);
    let (_, _) = db.add_kotlin(kt_host);
    let (java_kt, _) = db.add_java(java_kt_import);
    db.seal_workspace();
    let db = db.db();

    let imports: Vec<_> = full_root(db, consumer)
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::IMPORT_DECL)
        .collect();
    assert_eq!(imports.len(), 4);

    let run_segs = name_segments(&imports[0]);
    let run_callables = imported_callables(db, consumer, &run_segs);
    assert_eq!(run_callables.len(), 2);
    assert!(
        run_callables
            .iter()
            .all(|s| matches!(s, DefKind::Function(_)))
    );
    assert!(
        imported_member(db, consumer, run_segs.last().unwrap(), false) == Some(run_callables[0])
    );

    let num_segs = name_segments(&imports[1]);
    let num_callables = imported_callables(db, consumer, &num_segs);
    assert_eq!(num_callables.len(), 1);
    assert!(matches!(num_callables[0], DefKind::Field(_)));
    assert!(
        imported_member(db, consumer, num_segs.last().unwrap(), false) == Some(num_callables[0])
    );

    let inst_segs = name_segments(&imports[2]);
    assert!(imported_callables(db, consumer, &inst_segs).is_empty());
    assert!(imported_member(db, consumer, inst_segs.last().unwrap(), false).is_none());

    // Non-static Java import yields no callables.
    assert!(imported_callables(db, consumer, &name_segments(&imports[3])).is_empty());

    // Java static import of Kotlin `@JvmStatic` property: declared vs projected.
    let kt_imp = full_root(db, java_kt)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::IMPORT_DECL)
        .expect("import");
    let get_prop_tok = name_segments(&kt_imp).pop().expect("getProp");
    let declared = imported_member(db, java_kt, &get_prop_tok, false).expect("declared prop");
    let projected = imported_member(db, java_kt, &get_prop_tok, true).expect("projected getter");
    assert!(matches!(declared, DefKind::Property(_)));
    assert_eq!(
        def_name(db, symbol_view(db, java_kt), &declared).as_deref(),
        Some("prop")
    );
    assert!(matches!(projected, DefKind::Function(_)));
    assert_eq!(
        def_name(db, view_of(db, java_kt), &projected).as_deref(),
        Some("getProp")
    );
}

#[test]
fn kotlin_imports_cover_top_level_companion_object_and_nested_typealias() {
    let lib_src = "\
package lib
fun helper() {}
fun helper(x: Int) {}
val flag = true
typealias TopAlias = Box
class Box {
    companion object { fun make() = Box(); val ZERO = 0 }
    typealias NestedAlias = Box
}
object Single { fun ping() {} }
";
    let user_src = "\
import lib.helper
import lib.flag
import lib.TopAlias
import lib.Box.Companion.make
import lib.Box.Companion.ZERO
import lib.Box.NestedAlias
import lib.Single.ping
class User
";
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (user_file, _) = db.add_kotlin(user_src);
    let (java_user, _) = db.add_java("import lib.Box.NestedAlias;\nclass JUser {}\n");
    db.seal_workspace();
    let db = db.db();

    let DefKind::Type(box_tid) = symbol_at(db, lib_file, offset_of(lib_src, "Box {")).expect("Box")
    else {
        panic!("expected Type");
    };
    let imports: Vec<_> = full_root(db, user_file)
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE)
        .collect();
    assert_eq!(imports.len(), 7);

    let helper_segs = name_segments(&imports[0]);
    let top_helpers = imported_top_level(db, user_file, &helper_segs[..1], "helper");
    assert_eq!(top_helpers.len(), 2);
    let helper_syms = imported_callables(db, user_file, &helper_segs);
    assert_eq!(helper_syms.len(), 2);
    assert!(callable_symbol(db, user_file, top_helpers[0]) == helper_syms[0]);
    assert!(
        imported_member(db, user_file, helper_segs.last().unwrap(), false) == Some(helper_syms[0])
    );
    assert!(imported_top_level(db, user_file, &helper_segs[..1], "missing").is_empty());

    let flag_segs = name_segments(&imports[1]);
    let top_flags = imported_top_level(db, user_file, &flag_segs[..1], "flag");
    assert_eq!(top_flags.len(), 1);
    assert!(matches!(top_flags[0], CallableTarget::Property(_)));
    let flag_sym = callable_symbol(db, user_file, top_flags[0]);
    assert!(imported_member(db, user_file, flag_segs.last().unwrap(), false) == Some(flag_sym));

    let top_alias_segs = name_segments(&imports[2]);
    let CallableTarget::TypeAlias(top_alias_loc) =
        imported_top_level(db, user_file, &top_alias_segs[..1], "TopAlias")[0]
    else {
        panic!("expected TypeAlias");
    };
    assert!(imported_callables(db, user_file, &top_alias_segs).is_empty());
    let expected_top_alias = alias_symbol(db, top_alias_loc);
    assert!(
        callable_symbol(db, user_file, CallableTarget::TypeAlias(top_alias_loc))
            == expected_top_alias
    );
    assert!(
        qualified_symbol(
            db,
            user_file,
            SyntaxKind::KT_IMPORT_DIRECTIVE,
            &top_alias_segs,
            &[]
        ) == Some(expected_top_alias)
    );
    assert_eq!(alias_class(db, user_file, top_alias_loc), Some(box_tid));

    assert_eq!(
        imported_callables(db, user_file, &name_segments(&imports[3])).len(),
        1
    );
    let zero_segs = name_segments(&imports[4]);
    assert!(matches!(
        imported_member(db, user_file, zero_segs.last().unwrap(), false),
        Some(DefKind::Property(_))
    ));

    let nested_segs = name_segments(&imports[5]);
    let nested_alias = imported_nested_alias(db, user_file, &nested_segs[..2], "NestedAlias")
        .expect("NestedAlias");
    let DefKind::TypeAlias(nested_loc) = nested_alias else {
        panic!("expected TypeAlias");
    };
    assert_eq!(alias_class(db, user_file, nested_loc), Some(box_tid));
    assert!(
        qualified_symbol(
            db,
            user_file,
            SyntaxKind::KT_IMPORT_DIRECTIVE,
            &nested_segs,
            &[]
        ) == Some(nested_alias)
    );
    assert!(imported_nested_alias(db, user_file, &nested_segs[..2], "NoSuch").is_none());
    assert!(
        imported_nested_alias(
            db,
            java_user,
            &import_qualifier_tokens(db, java_user),
            "NestedAlias"
        )
        .is_none()
    );

    assert_eq!(
        imported_callables(db, user_file, &name_segments(&imports[6])).len(),
        1
    );
}

#[test]
fn qualified_symbol_and_resolve_segments_handle_packages_enclosing_and_type_param_shadowing() {
    let java_src = "\
package a.b.c;
class Outer { class Inner {} Inner field; }
class Sub<Outer> extends Outer.Inner {}
";
    let (db_j, file_j) = single_java_sealed(java_src);
    let db_j = db_j.db();
    let root_j = full_root(db_j, file_j);

    let pkg_decl = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PACKAGE_DECL)
        .expect("pkg");
    let pkg_segs = name_segments(&pkg_decl);
    assert!(
        matches!(qualified_symbol(db_j, file_j, SyntaxKind::PACKAGE_DECL, &pkg_segs[..1], &[]), Some(DefKind::Package(n)) if n.text(db_j) == "a")
    );
    assert!(
        matches!(qualified_symbol(db_j, file_j, SyntaxKind::PACKAGE_DECL, &pkg_segs[..2], &[]), Some(DefKind::Package(n)) if n.text(db_j) == "a.b")
    );
    assert!(
        matches!(qualified_symbol(db_j, file_j, SyntaxKind::PACKAGE_DECL, &pkg_segs[..3], &[]), Some(DefKind::Package(n)) if n.text(db_j) == "a.b.c")
    );
    assert!(resolve_segments(db_j, file_j, &[], &[]).is_none());

    let inner_ref = token_at_needle(db_j, file_j, java_src, "Inner field");
    let resolved = resolve_segments(
        db_j,
        file_j,
        std::slice::from_ref(&inner_ref),
        &[SmolStr::new_static("Outer")],
    )
    .expect("Outer.Inner");
    assert_eq!(resolved.fqn(db_j).display(), "a.b.c.Outer.Inner");
    assert!(resolve_segments(db_j, file_j, &[inner_ref], &[]).is_none());

    // In Java, header type parameter `Outer` hides `Outer` even before a dot.
    let ext_type = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::SUPER_CLASS)
        .expect("extends")
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_TYPE)
        .expect("Outer.Inner");
    assert!(resolve_segments(db_j, file_j, &name_segments(&ext_type), &[]).is_none());

    let (db_bad, file_bad) = single_java_sealed("class C { no.such.Pkg field; }\n");
    let bad_ty = full_root(db_bad.db(), file_bad)
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_TYPE)
        .expect("bad type");
    assert!(
        qualified_symbol(
            db_bad.db(),
            file_bad,
            SyntaxKind::CLASS_TYPE,
            &name_segments(&bad_ty)[..1],
            &[]
        )
        .is_none()
    );
}

#[test]
fn module_info_directive_names_directive_type_names_and_symbol_resolution() {
    let api_src = "package com.example.api;\npublic interface Service {}\n";
    let impl_src = "package com.example.internal;\nimport com.example.api.Service;\npublic class ImplA implements Service {}\npublic class ImplB implements Service {}\n";
    let module_src = "\
open module com.example.app {
    requires static transitive java.base;
    exports com.example.api to com.example.client, com.example.test;
    opens com.example.internal to com.example.test;
    uses com.example.api.Service;
    provides com.example.api.Service with com.example.internal.ImplA, com.example.internal.ImplB;
}
";
    let mut db = TestDb::new();
    let (api_file, _) = db.add_java(api_src);
    let (impl_file, _) = db.add_java(impl_src);
    let (mod_file, _) = db.add_file_at("module-info.java", module_src, Language::Java);
    db.seal_workspace();
    let db = db.db();

    let directives: Vec<_> = full_root(db, mod_file)
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .collect();
    assert_eq!(directives.len(), 5);

    let join = |names: Vec<Vec<SyntaxToken>>| -> Vec<String> {
        names.into_iter().map(|s| texts(s).join(".")).collect()
    };
    let (kw0, n0) = directive_names(&directives[0]);
    assert_eq!(
        (kw0.as_deref(), join(n0)),
        (Some("requires"), vec!["java.base".to_owned()])
    );
    assert!(directive_type_names(&directives[0]).is_empty());

    let (kw1, n1) = directive_names(&directives[1]);
    assert_eq!(kw1.as_deref(), Some("exports"));
    assert_eq!(
        join(n1),
        ["com.example.api", "com.example.client", "com.example.test"]
    );
    assert!(directive_type_names(&directives[1]).is_empty());

    let (kw2, n2) = directive_names(&directives[2]);
    assert_eq!(kw2.as_deref(), Some("opens"));
    assert_eq!(join(n2), ["com.example.internal", "com.example.test"]);
    assert!(directive_type_names(&directives[2]).is_empty());

    let (kw3, n3) = directive_names(&directives[3]);
    assert_eq!(kw3.as_deref(), Some("uses"));
    assert_eq!(join(n3), ["com.example.api.Service"]);
    assert_eq!(
        join(directive_type_names(&directives[3])),
        ["com.example.api.Service"]
    );

    let (kw4, n4) = directive_names(&directives[4]);
    let expected_provides = [
        "com.example.api.Service",
        "com.example.internal.ImplA",
        "com.example.internal.ImplB",
    ];
    assert_eq!(kw4.as_deref(), Some("provides"));
    assert_eq!(join(n4), expected_provides);
    assert_eq!(
        join(directive_type_names(&directives[4])),
        expected_provides
    );

    let service_sym = symbol_at(db, api_file, offset_of(api_src, "Service")).expect("Service");
    let impl_a_sym = symbol_at(db, impl_file, offset_of(impl_src, "ImplA")).expect("ImplA");
    let impl_b_sym = symbol_at(db, impl_file, offset_of(impl_src, "ImplB")).expect("ImplB");
    assert!(symbol_at(db, mod_file, nth_offset(module_src, "Service", 0)) == Some(service_sym));
    assert!(symbol_at(db, mod_file, nth_offset(module_src, "Service", 1)) == Some(service_sym));
    assert!(symbol_at(db, mod_file, offset_of(module_src, "ImplA")) == Some(impl_a_sym));
    assert!(symbol_at(db, mod_file, offset_of(module_src, "ImplB")) == Some(impl_b_sym));
}

#[test]
fn enclosing_class_path_excludes_classes_whose_header_contains_token() {
    let java_src =
        "class Base {}\nclass Outer extends Base { class Inner extends Base { int field; } }\n";
    let (db_j, file_j) = single_java_sealed(java_src);
    let root_j = full_root(db_j.db(), file_j);
    assert!(
        enclosing_class_path(&token_at_offset(&root_j, nth_offset(java_src, "Base", 1))).is_empty()
    );
    assert_eq!(
        enclosing_class_path(&token_at_offset(&root_j, nth_offset(java_src, "Base", 2))),
        ["Outer"]
    );
    assert_eq!(
        enclosing_class_path(&token_at_needle(db_j.db(), file_j, java_src, "field")),
        ["Outer", "Inner"]
    );

    let kt_src =
        "open class Base\nclass Outer : Base() { inner class Inner : Base() { val v = 1 } }\n";
    let (db_k, file_k) = single_kotlin_sealed(kt_src);
    let root_k = full_root(db_k.db(), file_k);
    assert!(
        enclosing_class_path(&token_at_offset(&root_k, nth_offset(kt_src, "Base", 1))).is_empty()
    );
    assert_eq!(
        enclosing_class_path(&token_at_offset(&root_k, nth_offset(kt_src, "Base", 2))),
        ["Outer"]
    );
    assert_eq!(
        enclosing_class_path(&token_at_needle(db_k.db(), file_k, kt_src, "v =")),
        ["Outer", "Inner"]
    );
}
