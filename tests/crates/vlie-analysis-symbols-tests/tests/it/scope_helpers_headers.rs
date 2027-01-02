// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::scope_helpers` covering test-source
//! classification, file availability gating, JPMS module directives, Java type
//! declaration classification, header predicates, and class-header scoping.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::type_name;
use vlie_analysis_symbols::scope_helpers::{
    class_header_at, classes_in_scope, decl_simple_name, directive_operand_segments,
    enclosing_class_path, file_availability, header_class_id, is_header_type_parameter,
    is_java_type_decl, is_test_source, scope_ancestors, written_in_header,
};
use vlie_core::Language;
use vlie_name_resolution::file_import_map;
use vlie_parse_queries::{MAX_ERRORS_PER_FILE, SyntaxNode};
use vlie_salsa::{
    AvailabilityLevel, CompilationId, Db, FileCompilations, FqName, FullParseObservations,
    SourcePaths, TestDb,
};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    full_root, offset_of, single_java_sealed, single_kotlin_sealed, token_at_offset,
};

fn node_at_in(root: &SyntaxNode, source: &str, context: &str, token: &str) -> SyntaxNode {
    let ctx_start = source
        .find(context)
        .unwrap_or_else(|| panic!("no {context:?}"));
    let rel = context
        .find(token)
        .unwrap_or_else(|| panic!("no {token:?} in {context:?}"));
    let offset = TextSize::try_from(ctx_start + rel).expect("offset fits");
    token_at_offset(root, offset)
        .parent()
        .expect("token parent")
}

fn direct_child(parent: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    parent
        .children()
        .find(|c| c.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?}"))
}

fn first_descendant(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?}"))
}

fn named_decl(root: &SyntaxNode, kind: SyntaxKind, wanted: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && type_name(n).as_deref() == Some(wanted))
        .unwrap_or_else(|| panic!("no {kind:?} named {wanted:?}"))
}

fn scope_class_names(node: &SyntaxNode) -> Vec<SmolStr> {
    classes_in_scope(node)
        .map(|d| type_name(&d).expect("type name"))
        .collect()
}

fn strs(items: &[SmolStr]) -> Vec<&str> {
    items.iter().map(SmolStr::as_str).collect()
}

fn comp_id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new(name),
    }
}

#[test]
fn is_test_source_without_compilations_and_with_module_compilations() {
    let mut db = TestDb::new();
    let (main_f, main_id) = db.add_file_at("src/test/java/InMain.java", "", Language::Java);
    let (test_f, test_id) = db.add_file_at("src/main/java/InTest.java", "", Language::Java);
    let (android_f, _) = db.add_file_at("src/androidTest/java/Az.java", "", Language::Java);
    let (win_f, _) = db.add_file_at("src\\test\\java\\Win.java", "", Language::Java);
    let (lib_t_f, lib_t_id) = db.add_file_at("lib/src/test/kotlin/U.kt", "", Language::Kotlin);
    let (lib_it_f, lib_it_id) = db.add_file_at("lib/src/it/kotlin/M.kt", "", Language::Kotlin);
    let (loose_f, _) = db.add_file_at("src/test/kotlin/Loose.kt", "", Language::Kotlin);
    db.seal_workspace();

    // Without FileCompilations, every path counts as production regardless of directory naming.
    for sf in [main_f, test_f, android_f, win_f, lib_t_f, lib_it_f, loose_f] {
        assert!(!is_test_source(db.db(), sf));
        assert!(!vlie_analysis_symbols::is_test_source(db.db(), sf));
    }

    let app_main = comp_id(":app", "main");
    let app_test = comp_id(":app", "test");
    let lib_test = comp_id(":lib", "test");
    let lib_it = comp_id(":lib", "integrationTest");

    let fc = FileCompilations::builder(
        BTreeMap::from([
            (main_id, app_main),
            (test_id, app_test.clone()),
            (lib_t_id, lib_test),
            (lib_it_id, lib_it.clone()),
        ]),
        BTreeMap::new(),
    )
    .tests(BTreeSet::from([app_test, lib_it]))
    .new(db.db());
    db.db_mut().set_file_compilations(fc);

    assert!(!is_test_source(db.db(), main_f));
    assert!(is_test_source(db.db(), test_f));
    assert!(vlie_analysis_symbols::is_test_source(db.db(), test_f));
    assert!(!is_test_source(db.db(), lib_t_f));
    assert!(is_test_source(db.db(), lib_it_f));
    assert!(!is_test_source(db.db(), loose_f));
    assert!(!is_test_source(db.db(), android_f));
}

#[test]
fn file_availability_preserves_healthy_files_and_downgrades_slow_parses() {
    let (mut db, sf) = single_java_sealed("class SlowTarget { int x = 1; }");
    let (db_kt, sf_kt) = single_kotlin_sealed("class Healthy(val n: Int)");
    let all_levels = [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ];
    for level in all_levels {
        assert_eq!(file_availability(db.db(), sf, level), level);
        assert_eq!(
            vlie_analysis_symbols::file_availability(db.db(), sf, level),
            level
        );
        assert_eq!(file_availability(db_kt.db(), sf_kt, level), level);
    }

    let fid = sf.file_id(db.db());
    let hash = sf.content_hash(db.db());
    // Exactly 5s is at threshold, not strictly greater.
    db.full_parse_observations()
        .record(fid, hash, Duration::from_secs(5));
    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::FullSemantic
    );

    // Above 5s downgrades FullyParsed and FullSemantic; lower levels return unchanged.
    db.full_parse_observations()
        .record(fid, hash, Duration::from_secs(6));
    for (req, want) in [
        (AvailabilityLevel::Lexical, AvailabilityLevel::Lexical),
        (
            AvailabilityLevel::OpenFilesParsed,
            AvailabilityLevel::OpenFilesParsed,
        ),
        (
            AvailabilityLevel::FullyParsed,
            AvailabilityLevel::OpenFilesParsed,
        ),
        (
            AvailabilityLevel::FullSemantic,
            AvailabilityLevel::OpenFilesParsed,
        ),
    ] {
        assert_eq!(file_availability(db.db(), sf, req), want);
    }

    // Editing content changes the hash and clears the downgrade.
    db.set_file_text(sf, "class SlowTarget { int x = 2; }");
    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::FullSemantic
    );

    // Injectable elapsed clock marks slowness during full_cst forced by file_availability.
    let mut slow_db = TestDb::new();
    slow_db
        .db_mut()
        .set_parse_observations(FullParseObservations::with_elapsed(|_| {
            Duration::from_secs(6)
        }));
    let (slow_sf, _) = slow_db.add_kotlin("class Measured(val n: Int)");
    slow_db.seal_workspace();
    assert_eq!(
        file_availability(slow_db.db(), slow_sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::OpenFilesParsed
    );
}

#[test]
fn file_availability_downgrades_at_error_cap_and_exempts_source_path_files() {
    let mut db = TestDb::new();
    let (few, _) = db.add_java("class Few { void f() { int = 1; } }");
    let j_src = format!(
        "class B {{\n void g() {{ {} }}\n}}\n",
        "int = 1; ".repeat(MAX_ERRORS_PER_FILE + 5)
    );
    let (j_broken, j_id) = db.add_java(&j_src);
    let k_src = format!(
        "fun g() {{ {} }}\n",
        "val = 1; ".repeat(MAX_ERRORS_PER_FILE + 5)
    );
    let (k_broken, k_id) = db.add_kotlin(&k_src);
    db.seal_workspace();

    let avail = |db: &dyn Db, sf, lvl| file_availability(db, sf, lvl);
    assert!(
        vlie_parse_queries::queries::full_cst(db.db(), j_broken)
            .errors
            .len()
            >= MAX_ERRORS_PER_FILE
    );
    for (sf, req, want) in [
        (
            few,
            AvailabilityLevel::FullSemantic,
            AvailabilityLevel::FullSemantic,
        ),
        (
            j_broken,
            AvailabilityLevel::Lexical,
            AvailabilityLevel::Lexical,
        ),
        (
            j_broken,
            AvailabilityLevel::FullyParsed,
            AvailabilityLevel::OpenFilesParsed,
        ),
        (
            j_broken,
            AvailabilityLevel::FullSemantic,
            AvailabilityLevel::OpenFilesParsed,
        ),
        (
            k_broken,
            AvailabilityLevel::FullSemantic,
            AvailabilityLevel::OpenFilesParsed,
        ),
    ] {
        assert_eq!(avail(db.db(), sf, req), want);
    }

    // Source-path files bypass both error-cap and slow-parse downgrades.
    let k_hash = k_broken.content_hash(db.db());
    db.full_parse_observations()
        .record(k_id, k_hash, Duration::from_secs(10));
    let sp = SourcePaths::new(db.db(), BTreeMap::new(), None, BTreeSet::from([j_id, k_id]));
    db.db_mut().set_source_paths(sp);

    for (sf, lvl) in [
        (j_broken, AvailabilityLevel::FullSemantic),
        (k_broken, AvailabilityLevel::FullyParsed),
        (k_broken, AvailabilityLevel::FullSemantic),
    ] {
        assert_eq!(avail(db.db(), sf, lvl), lvl);
    }
}

#[test]
fn directive_operand_segments_covers_all_jpms_directives_and_non_directives() {
    let source = "\
module com.example.app {
    requires java.sql;
    requires transitive com.example.core;
    requires static transitive com.example.opt;
    requires transitive;
    exports com.example.api;
    exports com.example.internal to mod.alpha, mod.beta.sub;
    opens com.example.model;
    opens com.example.model to org.reflect, org.json.core;
    uses com.example.spi.Driver;
    provides com.example.spi.Driver with com.impl.First, com.impl.Second;
}
";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("module-info.java", source, Language::Java);
    db.seal_workspace();
    let root = full_root(db.db(), file);

    let directives: Vec<SyntaxNode> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .collect();
    let expected: &[(&str, &[&[&str]])] = &[
        ("requires", &[&["java", "sql"]]),
        ("requires", &[&["com", "example", "core"]]),
        ("requires", &[&["com", "example", "opt"]]),
        ("requires", &[&["transitive"]]),
        ("exports", &[&["com", "example", "api"]]),
        (
            "exports",
            &[
                &["com", "example", "internal"],
                &["mod", "alpha"],
                &["mod", "beta", "sub"],
            ],
        ),
        ("opens", &[&["com", "example", "model"]]),
        (
            "opens",
            &[
                &["com", "example", "model"],
                &["org", "reflect"],
                &["org", "json", "core"],
            ],
        ),
        ("uses", &[&["com", "example", "spi", "Driver"]]),
        (
            "provides",
            &[
                &["com", "example", "spi", "Driver"],
                &["com", "impl", "First"],
                &["com", "impl", "Second"],
            ],
        ),
    ];
    assert_eq!(directives.len(), expected.len());

    for (directive, &(exp_kw, exp_ops)) in directives.iter().zip(expected) {
        let (kw, operands) = directive_operand_segments(directive);
        assert_eq!(kw.as_deref(), Some(exp_kw));
        let got: Vec<Vec<&str>> = operands
            .iter()
            .map(|op| op.iter().map(|(s, _)| s.as_str()).collect())
            .collect();
        let want: Vec<Vec<&str>> = exp_ops.iter().map(|op| op.to_vec()).collect();
        assert_eq!(got, want);
        for (seg, range) in operands.iter().flatten() {
            let slice = source
                .get(usize::from(range.start())..usize::from(range.end()))
                .expect("valid range");
            assert_eq!(slice.trim(), seg.as_str());
        }
    }

    // Non-directive nodes: CLASS_BODY/CLASS_DECL yield empty; PACKAGE_DECL yields segments with no keyword.
    let (db_p, sf_p) = single_java_sealed("package com.example.app;\nclass Plain { int x = 1; }\n");
    let root_p = full_root(db_p.db(), sf_p);
    for kind in [SyntaxKind::CLASS_BODY, SyntaxKind::CLASS_DECL] {
        assert_eq!(
            directive_operand_segments(&first_descendant(&root_p, kind)),
            (None, Vec::new())
        );
    }
    let (kw, ops) =
        directive_operand_segments(&first_descendant(&root_p, SyntaxKind::PACKAGE_DECL));
    assert_eq!(kw, None);
    let segs: Vec<Vec<&str>> = ops
        .iter()
        .map(|op| op.iter().map(|(s, _)| s.as_str()).collect())
        .collect();
    assert_eq!(segs, vec![vec!["com", "example", "app"]]);
}

#[test]
fn is_java_type_decl_and_decl_simple_name() {
    use SyntaxKind as K;
    for kind in [
        K::CLASS_DECL,
        K::INTERFACE_DECL,
        K::ENUM_DECL,
        K::RECORD_DECL,
    ] {
        assert!(is_java_type_decl(kind), "{kind:?}");
    }
    for kind in [
        K::ANNOTATION_DECL,
        K::METHOD_DECL,
        K::CONSTRUCTOR_DECL,
        K::FIELD_DECL,
        K::BLOCK,
        K::CLASS_BODY,
        K::MODULE_DECL,
        K::SOURCE_FILE,
        K::KT_CLASS_DECL,
        K::KT_OBJECT_DECL,
        K::KT_FUN_DECL,
        K::KT_PROPERTY_DECL,
        K::KT_TYPEALIAS_DECL,
        K::KT_SOURCE_FILE,
    ] {
        assert!(!is_java_type_decl(kind), "{kind:?}");
    }

    let java_source = "\
class Alpha<T> { Alpha() {} int fieldA, fieldB; void work() {} }
interface Beta {}
enum Gamma { ONE }
record Delta(int comp) {}
@interface Epsilon {}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    for (kind, expected) in [
        (K::CLASS_DECL, Some("Alpha")),
        (K::CONSTRUCTOR_DECL, Some("Alpha")),
        (K::METHOD_DECL, Some("work")),
        (K::TYPE_PARAM, Some("T")),
        (K::INTERFACE_DECL, Some("Beta")),
        (K::ENUM_DECL, Some("Gamma")),
        (K::ENUM_CONSTANT, Some("ONE")),
        (K::RECORD_DECL, Some("Delta")),
        (K::RECORD_COMPONENT, Some("comp")),
        (K::ANNOTATION_DECL, Some("Epsilon")),
        (K::FIELD_DECL, None),
    ] {
        assert_eq!(
            decl_simple_name(&first_descendant(&root_j, kind)).as_deref(),
            expected
        );
    }
    let declarators: Vec<SmolStr> = root_j
        .descendants()
        .filter(|n| n.kind() == K::DECLARATOR)
        .filter_map(|n| decl_simple_name(&n))
        .collect();
    assert_eq!(strs(&declarators), vec!["fieldA", "fieldB"]);

    // Compact source file's implicit CLASS_DECL has no NAME child.
    let mut c_db = TestDb::new();
    let (c_sf, _) = c_db.add_file_at(
        "src/Compact.java",
        "void main() { int x = 1; }",
        Language::Java,
    );
    c_db.seal_workspace();
    assert_eq!(
        decl_simple_name(&first_descendant(
            &full_root(c_db.db(), c_sf),
            K::CLASS_DECL
        )),
        None
    );

    // Kotlin declarations use KT_NAME rather than NAME.
    let kt_source = "\
class `Backtick Class` { companion object {} fun ktFun() {} val ktProp = 1 }
object KtObj
typealias KtAlias = Int
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);
    for kind in [
        K::KT_CLASS_DECL,
        K::KT_OBJECT_DECL,
        K::KT_FUN_DECL,
        K::KT_PROPERTY_DECL,
        K::KT_TYPEALIAS_DECL,
    ] {
        assert_eq!(decl_simple_name(&first_descendant(&root_k, kind)), None);
    }
}

#[test]
fn written_in_header_java_and_kotlin_clauses_supertypes_modifiers_and_body() {
    let java_source = "\
@Ann
sealed class Sub<T extends Bound> extends Base implements Iface permits Leaf {
    @MAnn <M extends MBound> void method() {}
    int bodyField;
}
interface SubIface<K> extends ParentA, ParentB {}
record Pair<A>(A first) {}
@Ann @interface MyAnno {}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    let sub = named_decl(&root_j, SyntaxKind::CLASS_DECL, "Sub");
    let sub_iface = named_decl(&root_j, SyntaxKind::INTERFACE_DECL, "SubIface");
    let pair = named_decl(&root_j, SyntaxKind::RECORD_DECL, "Pair");
    let my_anno = named_decl(&root_j, SyntaxKind::ANNOTATION_DECL, "MyAnno");
    let method = first_descendant(&root_j, SyntaxKind::METHOD_DECL);
    for (owner, part_k, ctx, tok, want) in [
        (&sub, SyntaxKind::MODIFIER_LIST, "@Ann\nsealed", "Ann", true),
        (
            &sub,
            SyntaxKind::TYPE_PARAM_LIST,
            "extends Bound",
            "Bound",
            true,
        ),
        (&sub, SyntaxKind::SUPER_CLASS, "extends Base", "Base", true),
        (
            &sub,
            SyntaxKind::IMPLEMENTS_LIST,
            "implements Iface",
            "Iface",
            true,
        ),
        (&sub, SyntaxKind::PERMITS_LIST, "permits Leaf", "Leaf", true),
        (
            &sub,
            SyntaxKind::CLASS_BODY,
            "int bodyField",
            "bodyField",
            false,
        ),
        (
            &sub_iface,
            SyntaxKind::EXTENDS_LIST,
            "extends ParentA",
            "ParentA",
            true,
        ),
        (&pair, SyntaxKind::PARAM_LIST, "(A first)", "A", false),
        (
            &my_anno,
            SyntaxKind::MODIFIER_LIST,
            "@Ann @interface",
            "Ann",
            true,
        ),
        (
            &method,
            SyntaxKind::MODIFIER_LIST,
            "@MAnn <M",
            "MAnn",
            false,
        ),
        (
            &method,
            SyntaxKind::TYPE_PARAM_LIST,
            "extends MBound",
            "MBound",
            false,
        ),
    ] {
        let part = direct_child(owner, part_k);
        assert_eq!(
            written_in_header(owner, &part, &node_at_in(&root_j, java_source, ctx, tok)),
            want
        );
    }

    let kt_source = "\
@Ann
class Sub<T : TpBound>(val p: CtorType, d: Iface) : Iface by d, Base<Arg>(ctorArg) where T : WhereBound {
    @FunAnn fun work() {}
    val bodyProp: BodyType = TODO()
}
class FnSub : () -> Unit
class NullSub : BadNull?
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);
    let k_sub = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "Sub");
    let fn_sub = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "FnSub");
    let null_sub = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "NullSub");
    let fun_decl = first_descendant(&root_k, SyntaxKind::KT_FUN_DECL);
    for (owner, part_k, ctx, tok, want) in [
        (
            &k_sub,
            SyntaxKind::KT_MODIFIER_LIST,
            "@Ann\nclass",
            "Ann",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_TYPE_PARAM_LIST,
            "T : TpBound",
            "TpBound",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_TYPE_CONSTRAINT_LIST,
            "where T : WhereBound",
            "WhereBound",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
            "p: CtorType",
            "CtorType",
            false,
        ),
        (
            &k_sub,
            SyntaxKind::KT_CLASS_BODY,
            "bodyProp: BodyType",
            "BodyType",
            false,
        ),
        (
            &k_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            ", Base<Arg>",
            "Base",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            "Base<Arg>",
            "Arg",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            ": Iface by d",
            "Iface",
            true,
        ),
        (
            &k_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            "(ctorArg)",
            "ctorArg",
            false,
        ),
        (
            &k_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            "Iface by d,",
            "d",
            false,
        ),
        (
            &fn_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            "() -> Unit",
            "Unit",
            true,
        ),
        (
            &null_sub,
            SyntaxKind::KT_SUPER_TYPE_LIST,
            ": BadNull?",
            "BadNull",
            true,
        ),
        (
            &fun_decl,
            SyntaxKind::KT_MODIFIER_LIST,
            "@FunAnn fun",
            "FunAnn",
            false,
        ),
    ] {
        let part = direct_child(owner, part_k);
        assert_eq!(
            written_in_header(owner, &part, &node_at_in(&root_k, kt_source, ctx, tok)),
            want
        );
    }
}

#[test]
fn class_header_at_java_and_kotlin_headers_bodies_and_nested_decls() {
    let java_source = "\
package demo;
import java.util.List;
@OuterAnn
sealed class Outer<T extends OuterBound> extends OuterBase implements OuterIface permits Inner {
    <M extends MethodBound> void m() {}
    List field;
    class Inner extends InnerBase { int innerField; }
}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    let j_outer = named_decl(&root_j, SyntaxKind::CLASS_DECL, "Outer");
    let j_inner = named_decl(&root_j, SyntaxKind::CLASS_DECL, "Inner");

    for (ctx, tok, want) in [
        ("@OuterAnn", "OuterAnn", Some(&j_outer)),
        ("extends OuterBound", "OuterBound", Some(&j_outer)),
        ("extends OuterBase", "OuterBase", Some(&j_outer)),
        ("implements OuterIface", "OuterIface", Some(&j_outer)),
        ("permits Inner", "Inner", Some(&j_outer)),
        ("extends InnerBase", "InnerBase", Some(&j_inner)),
        ("package demo;", "demo", None),
        ("import java.util.List;", "List", None),
        ("extends MethodBound", "MethodBound", None),
        ("List field;", "field", None),
        ("int innerField;", "innerField", None),
    ] {
        assert_eq!(
            class_header_at(&node_at_in(&root_j, java_source, ctx, tok)).as_ref(),
            want
        );
    }

    let kt_source = "\
@OuterAnn
class Outer<T : TpBound>(val p: ParamType, d: Iface) : Iface by d, Super<Arg>(ctorArg) where T : WBound {
    val prop: BodyType = TODO()
    class Inner : InnerBase()
    object Obj : ObjBase()
}
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);
    let k_outer = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "Outer");
    let k_inner = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "Inner");
    let k_obj = named_decl(&root_k, SyntaxKind::KT_OBJECT_DECL, "Obj");

    for (ctx, tok, want) in [
        ("@OuterAnn", "OuterAnn", Some(&k_outer)),
        ("T : TpBound", "TpBound", Some(&k_outer)),
        (", Super<Arg>", "Super", Some(&k_outer)),
        ("Super<Arg>", "Arg", Some(&k_outer)),
        (": Iface by d", "Iface", Some(&k_outer)),
        ("where T : WBound", "WBound", Some(&k_outer)),
        (": InnerBase()", "InnerBase", Some(&k_inner)),
        (": ObjBase()", "ObjBase", Some(&k_obj)),
        ("val p: ParamType", "ParamType", None),
        ("(ctorArg)", "ctorArg", None),
        ("Iface by d,", "d", None),
        ("val prop: BodyType", "BodyType", None),
    ] {
        assert_eq!(
            class_header_at(&node_at_in(&root_k, kt_source, ctx, tok)).as_ref(),
            want
        );
    }
}

#[test]
fn scope_ancestors_and_classes_in_scope_java_and_kotlin() {
    let java_source = "\
class Outer extends TopBase {
    interface Middle {
        enum Inner implements InnerIface {
            ITEM;
            int value;
            void run() { Runnable r = () -> { int local = 1; }; }
        }
    }
}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    let outer = named_decl(&root_j, SyntaxKind::CLASS_DECL, "Outer");
    let inner = named_decl(&root_j, SyntaxKind::ENUM_DECL, "Inner");

    let inner_anc: Vec<_> = scope_ancestors(&node_at_in(
        &root_j,
        java_source,
        "implements InnerIface",
        "InnerIface",
    ))
    .collect();
    assert!(!inner_anc.contains(&inner) && inner_anc.contains(&outer));
    assert_eq!(
        inner_anc.last().map(SyntaxNode::kind),
        Some(SyntaxKind::SOURCE_FILE)
    );

    let top_anc: Vec<_> = scope_ancestors(&node_at_in(
        &root_j,
        java_source,
        "extends TopBase",
        "TopBase",
    ))
    .collect();
    assert!(!top_anc.contains(&outer));

    let local_anc: Vec<_> =
        scope_ancestors(&node_at_in(&root_j, java_source, "int local = 1", "local")).collect();
    let idx = |pred: fn(&SyntaxNode) -> bool| local_anc.iter().position(pred).expect("present");
    let idx_lambda = idx(|n| n.kind() == SyntaxKind::LAMBDA_EXPR);
    let idx_method = idx(|n| n.kind() == SyntaxKind::METHOD_DECL);
    let idx_inner = local_anc.iter().position(|n| n == &inner).expect("Inner");
    let idx_outer = local_anc.iter().position(|n| n == &outer).expect("Outer");
    assert!(idx_lambda < idx_method && idx_method < idx_inner && idx_inner < idx_outer);

    assert_eq!(
        strs(&scope_class_names(&inner)),
        vec!["Inner", "Middle", "Outer"]
    );
    for (ctx, tok, want) in [
        ("int value;", "value", &["Inner", "Middle", "Outer"][..]),
        (
            "implements InnerIface",
            "InnerIface",
            &["Middle", "Outer"][..],
        ),
        ("extends TopBase", "TopBase", &[][..]),
    ] {
        assert_eq!(
            strs(&scope_class_names(&node_at_in(
                &root_j,
                java_source,
                ctx,
                tok
            ))),
            want
        );
    }

    let kt_source = "\
class Outer {
    inner class Inner(p: Param) : Base(arg) {
        companion object : CompBase { val v = 1 }
    }
}
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);
    let k_outer = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "Outer");
    let k_inner = named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, "Inner");

    let super_anc: Vec<_> =
        scope_ancestors(&node_at_in(&root_k, kt_source, ": Base(arg)", "Base")).collect();
    assert!(!super_anc.contains(&k_inner) && super_anc.contains(&k_outer));
    for (ctx, tok) in [("p: Param", "Param"), ("(arg)", "arg")] {
        let anc: Vec<_> = scope_ancestors(&node_at_in(&root_k, kt_source, ctx, tok)).collect();
        assert!(anc.contains(&k_inner) && anc.contains(&k_outer), "{ctx}");
    }
    for (ctx, tok, want) in [
        ("val v = 1", "v", &["Companion", "Inner", "Outer"][..]),
        (": CompBase", "CompBase", &["Inner", "Outer"][..]),
        (": Base(arg)", "Base", &["Outer"][..]),
        ("(arg)", "arg", &["Inner", "Outer"][..]),
        ("p: Param", "Param", &["Inner", "Outer"][..]),
    ] {
        assert_eq!(
            strs(&scope_class_names(&node_at_in(
                &root_k, kt_source, ctx, tok
            ))),
            want
        );
    }
}

#[test]
fn header_class_id_resolves_kotlin_headers_and_returns_none_for_java_or_body() {
    let java_source = "package com.example;\nclass Sub extends Base { int x; }\n";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    let j_imports = file_import_map(db_j.db(), sf_j);
    let j_base = node_at_in(&root_j, java_source, "extends Base", "Base");
    assert_eq!(header_class_id(db_j.db(), &j_imports, &j_base, &[]), None);

    let kt_source = "\
package com.example
class Top : TopBase
class Outer {
    class Inner(val p: ParamType) : InnerBase(ctorArg) {
        val bodyProp = 1
        companion object : CompBase
    }
    companion object Factory : FactoryBase
}
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let fid_k = sf_k.file_id(db_k.db());
    let root_k = full_root(db_k.db(), sf_k);
    let k_imports = file_import_map(db_k.db(), sf_k);

    for (ctx, tok, segments) in [
        (": TopBase", "TopBase", &["Top"][..]),
        (": InnerBase", "InnerBase", &["Outer", "Inner"][..]),
        (
            ": CompBase",
            "CompBase",
            &["Outer", "Inner", "Companion"][..],
        ),
        (": FactoryBase", "FactoryBase", &["Outer", "Factory"][..]),
    ] {
        let node = node_at_in(&root_k, kt_source, ctx, tok);
        let enc = enclosing_class_path(db_k.db(), fid_k, &node);
        let tid = header_class_id(db_k.db(), &k_imports, &node, &enc)
            .unwrap_or_else(|| panic!("expected TypeId for {tok}"));
        assert_eq!(
            tid.fqn(db_k.db()),
            FqName::from_segments("com.example", segments)
        );
    }

    for (ctx, tok) in [
        ("val bodyProp = 1", "bodyProp"),
        ("val p: ParamType", "ParamType"),
        ("(ctorArg)", "ctorArg"),
    ] {
        let node = node_at_in(&root_k, kt_source, ctx, tok);
        let enc = enclosing_class_path(db_k.db(), fid_k, &node);
        assert_eq!(
            header_class_id(db_k.db(), &k_imports, &node, &enc),
            None,
            "{tok}"
        );
    }

    let def_src = "class Root : RootBase\n";
    let (db_d, sf_d) = single_kotlin_sealed(def_src);
    let root_d = full_root(db_d.db(), sf_d);
    let imports_d = file_import_map(db_d.db(), sf_d);
    let node_d = node_at_in(&root_d, def_src, ": RootBase", "RootBase");
    let tid_d = header_class_id(db_d.db(), &imports_d, &node_d, &[]).expect("root TypeId");
    assert_eq!(tid_d.fqn(db_d.db()), FqName::from_segments("", &["Root"]));
}

#[test]
fn is_header_type_parameter_java_and_kotlin_headers_modifiers_nesting_and_body() {
    let java_source = "\
class Outer<T> {
    @Ann
    sealed class Inner<U, V extends U> extends Base<U> implements Iface<V> permits Sub {
        U field;
    }
}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);

    for (ctx, tok) in [
        ("extends Base<U>", "U"),
        ("implements Iface<V>", "V"),
        ("permits Sub", "Sub"),
        ("V extends U", "U"),
    ] {
        let node = node_at_in(&root_j, java_source, ctx, tok);
        assert!(is_header_type_parameter(&node, "U") && is_header_type_parameter(&node, "V"));
        assert!(!is_header_type_parameter(&node, "T") && !is_header_type_parameter(&node, "X"));
    }
    for (ctx, tok) in [("@Ann\n    sealed", "Ann"), ("U field;", "U")] {
        let node = node_at_in(&root_j, java_source, ctx, tok);
        assert!(!is_header_type_parameter(&node, "U") && !is_header_type_parameter(&node, "T"));
    }

    let kt_source = "\
class Outer<T> {
    @Ann
    class Inner<U, `V` : U>(val p: U) : Base<U>(ctorArg) where `V` : Comparable<U> {
        val body: U = TODO()
    }
}
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);

    for (ctx, tok) in [
        (": Base<U>", "U"),
        ("`V` : U", "U"),
        ("where `V` : Comparable<U>", "Comparable"),
    ] {
        let node = node_at_in(&root_k, kt_source, ctx, tok);
        assert!(is_header_type_parameter(&node, "U") && is_header_type_parameter(&node, "V"));
        assert!(!is_header_type_parameter(&node, "T") && !is_header_type_parameter(&node, "X"));
    }
    for (ctx, tok) in [
        ("@Ann\n    class", "Ann"),
        ("val p: U", "U"),
        ("(ctorArg)", "ctorArg"),
        ("val body: U", "U"),
    ] {
        let node = node_at_in(&root_k, kt_source, ctx, tok);
        assert!(!is_header_type_parameter(&node, "U") && !is_header_type_parameter(&node, "T"));
    }
    let outer_name = token_at_offset(&root_k, offset_of(kt_source, "Outer"))
        .parent()
        .expect("Outer parent");
    assert!(!is_header_type_parameter(&outer_name, "T"));
}
