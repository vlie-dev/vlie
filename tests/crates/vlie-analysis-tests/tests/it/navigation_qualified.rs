// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::navigation::{
    enclosing_class_path, imported_class_members, name_segments, qualified_symbol, symbol_at,
};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

fn test_db_with_fixtures(src: &str, kotlin: bool) -> (TestDb, SourceFile) {
    let (mut db, sf) = if kotlin {
        TestDb::single_kotlin(src)
    } else {
        TestDb::single_java(src)
    };
    let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![
        vlie_salsa::JarEntry::new(fixtures.join("kotlin-fixtures.jar"), [1u8; 16]),
        vlie_salsa::JarEntry::new(fixtures.join("java-fixtures.jar"), [2u8; 16]),
        vlie_salsa::JarEntry::new(fixtures.join("kotlin-legacy-1.3.jar"), [3u8; 16]),
        vlie_salsa::JarEntry::new(fixtures.join("kotlin-java-overloads.jar"), [4u8; 16]),
    ]);
    let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.seal_workspace();
    (db, sf)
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

/// Package, class and member lookups use Java's semantic identifier keys
/// while the token ranges still cover the source's original spelling.
#[test]
fn java_qualified_navigation_uses_normalized_names_and_written_ranges() {
    let declaration =
        r"package p.\u0073e\u200Blected; public class \u0043 { public static int f\u200Bo; }";
    let uses =
        r"package q; import p.\u0073e\u200Blected.\u0043; import static p.selected.C.f\u200Bo;";
    let mut fixture = TestDb::new();
    let (library, _) = fixture.add_java(declaration);
    let (file, _) = fixture.add_java(uses);
    fixture.seal_workspace();
    let db = fixture.db();
    let library_root = vlie_parse_queries::queries::full_cst(db, library).cst();
    let package = library_root
        .children()
        .find(|node| node.kind() == SyntaxKind::PACKAGE_DECL)
        .unwrap();
    let declared_package = name_segments(&package);
    let Some(DefKind::Package(package_name)) = qualified_symbol(
        db,
        library,
        SyntaxKind::PACKAGE_DECL,
        &declared_package,
        &[],
    ) else {
        panic!("expected a declared package");
    };
    assert_eq!(package_name.text(db), "p.selected");

    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let imports: Vec<Vec<SyntaxToken>> = root
        .children()
        .filter(|node| node.kind() == SyntaxKind::IMPORT_DECL)
        .map(|node| name_segments(&node))
        .collect();
    assert_eq!(imports.len(), 2);
    let source_range = |token: &SyntaxToken| {
        let range = token.text_range();
        &uses[usize::from(range.start())..usize::from(range.end())]
    };
    assert_eq!(source_range(&imports[0][1]), r"\u0073e\u200Blected");
    assert_eq!(source_range(&imports[0][2]), r"\u0043");
    assert_eq!(source_range(&imports[1][3]), r"f\u200Bo");
    assert!(
        qualified_symbol(db, file, SyntaxKind::IMPORT_DECL, &imports[0][..2], &[])
            == Some(DefKind::Package(package_name)),
        "import prefix resolves to the declared package"
    );

    let class_at = declaration.find(r"\u0043").unwrap() + 2;
    let class = symbol_at(db, library, u32::try_from(class_at).unwrap().into());
    assert!(class.is_some());
    assert!(
        qualified_symbol(db, file, SyntaxKind::IMPORT_DECL, &imports[0], &[]) == class,
        "import resolves to the declared class"
    );
    let member_at = declaration.find(r"f\u200Bo").unwrap() + 2;
    let member = symbol_at(db, library, u32::try_from(member_at).unwrap().into());
    assert!(matches!(member, Some(DefKind::Field(_))));
    let imported_at = imports[1][3].text_range().start() + rowan::TextSize::from(2);
    assert!(
        symbol_at(db, file, imported_at) == member,
        "static import resolves to the declared field"
    );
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
