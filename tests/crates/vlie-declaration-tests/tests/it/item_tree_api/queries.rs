// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter;
use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_item_tree::queries::*;
use vlie_item_tree::{ImportSpan, ItemTree, extract_item_tree};
use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};

fn setup_db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

/// Adds `text` as file `id` of `language` and returns its item tree and
/// import spans.
fn add(
    db: &mut VlieDatabase,
    id: u32,
    language: Language,
    text: &str,
) -> (Arc<ItemTree>, Arc<[ImportSpan]>) {
    let file_id = vlie_core::FileId::new(id);
    let sf = SourceFile::new(
        &*db,
        file_id,
        vlie_salsa::SourceText::from(text),
        ContentHash::of(text),
        language,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);
    (item_tree(&*db, sf).clone(), import_spans(&*db, sf))
}

/// Replaces file `id`'s text with `text` through the input setters, as
/// an edit does, and returns its item tree and import spans.
fn edit(db: &mut VlieDatabase, id: u32, text: &str) -> (Arc<ItemTree>, Arc<[ImportSpan]>) {
    let sf = db.lookup_file(vlie_core::FileId::new(id)).unwrap();
    sf.set_text(db).to(vlie_salsa::SourceText::from(text));
    sf.set_content_hash(db).to(ContentHash::of(text));
    (item_tree(&*db, sf).clone(), import_spans(&*db, sf))
}

/// A Java file whose first method's body is `body`, ahead of the
/// annotated members, a defaulted annotation element, enum constants
/// with arguments and a sibling class whose positions the body shifts.
fn java_file(header: &str, body: &str) -> String {
    format!(
        "{header}package com.example;\n\
         import java.util.List;\n\
         import static java.lang.Math.max;\n\
         public class Foo {{\n\
         \x20 void first() {{ {body} }}\n\
         \x20 @Deprecated(since = \"9\") int second(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
         \x20 @SuppressWarnings({{\"a\", \"b\"}}) List<String> names;\n\
         }}\n\
         @interface Ann {{ Mode mode() default Mode.ON; }}\n\
         enum Mode {{ ON(1), OFF(2) {{ void f() {{}} }}; Mode(int v) {{}} void f() {{}} }}\n\
         interface Shape {{ double area(); default double twice() {{ return 2 * area(); }} }}\n"
    )
}

/// A documented file whose members' comments are `first` and `second`
/// and whose `g` carries `tag`.
fn documented(first: &str, second: &str, tag: &str) -> String {
    format!(
        "package p;\n\
         import java.util.List;\n\
         {first}\n\
         public class Foo {{\n\
         \x20 {second}\n\
         \x20 @Deprecated(since = \"9\") int f(@SuppressWarnings(\"x\") int p) {{ return p; }}\n\
         \x20 /** Gets.{tag} */\n\
         \x20 List<String> g() {{ return null; }}\n\
         }}\n"
    )
}

/// A Kotlin file whose first function's body is `body` and whose second
/// function's expression body is `expression`, ahead of annotated and
/// defaulted declarations, a delegated and a `const` property, enum
/// entries with arguments and a sibling class.
fn kotlin_file(body: &str, expression: &str) -> String {
    format!(
        "package com.example\n\
         import kotlin.math.max\n\
         class Foo(@field:Deprecated(\"old\") val a: Int = 1, var b: String = \"b\") {{\n\
         \x20 fun first() {{ {body} }}\n\
         \x20 fun second() = {expression}\n\
         \x20 @Deprecated(\"use other\") fun third(x: Int = 2, y: Int) {{}}\n\
         \x20 val lazyValue by lazy {{ 1 }}\n\
         }}\n\
         const val LIMIT = 10\n\
         annotation class Ann(val mode: Mode = Mode.ON)\n\
         enum class Mode(val v: Int) {{ ON(1), OFF(2) {{ fun f() {{}} }} }}\n\
         interface Shape {{ fun area(): Double; fun twice() = 2 * area() }}\n"
    )
}

#[test]
fn item_tree_extracts_declarations() {
    let mut db = setup_db();
    let file_id = vlie_core::FileId::new(5);
    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::from("package com.example; public class Foo {}"),
        ContentHash::of("package com.example; public class Foo {}"),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);

    let tree = item_tree(&db, db.lookup_file(file_id).unwrap());
    assert_eq!(tree.file, file_id);
    assert_eq!(tree.items.len(), 1);
}

#[test]
fn compact_constructor_tracks_components_but_backdates_body_edits() {
    use vlie_item_tree::item_tree::{Item, MemberItem, Modifiers};

    let mut db = setup_db();
    let file = vlie_core::FileId::new(1);
    let source: Arc<str> = "record R(int... xs) { R { int n = 1; } }".into();
    let sf = SourceFile::new(
        &db,
        file,
        vlie_salsa::SourceText::Loaded(source.clone()),
        ContentHash::of(&source),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file, sf);

    let check = |tree: &ItemTree| {
        let Item::Class(record) = &tree.items[0] else {
            panic!("expected a record");
        };
        let mut constructors = record.members.iter().filter_map(|member| match member {
            MemberItem::Constructor(ctor) => Some(ctor),
            _ => None,
        });
        let ctor = constructors.next().unwrap();
        assert_ne!(ctor.ast_id, record.ast_id);
        assert_eq!(ctor.params, record.record_components);
        assert!(ctor.params[0].modifiers.contains(Modifiers::VARARG));
        assert!(constructors.next().is_none());
    };
    let original = item_tree(&db, sf).clone();
    check(&original);
    let header = file_header(&db, sf);

    let edited: Arc<str> = source.replace("1;", "2;").into();
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(edited.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
    assert_eq!(&original, item_tree(&db, sf));
    // A backdated tree keeps its dependent query's memoized allocation.
    assert!(Arc::ptr_eq(&header, &file_header(&db, sf)));

    let changed: Arc<str> = edited.replace("int...", "long...").into();
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(changed.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&changed));
    let updated = item_tree(&db, sf);
    assert_ne!(&original, updated);
    check(updated);
}

/// REQ-8130: an edit inside a Kotlin property initializer, delegate or accessor
/// body leaves the item tree equal, so Salsa backdates it and its readers.
#[test]
fn kotlin_property_initializer_edits_backdate() {
    let mut db = setup_db();
    let file = vlie_core::FileId::new(1);
    let source: Arc<str> = "class C {\n    val a = compute(1)\n    const val B = 1 + 2\n    val d by lazy { 1 }\n    var e: Int = 0\n        get() = field + 1\n}\n".into();
    let sf = SourceFile::new(
        &db,
        file,
        vlie_salsa::SourceText::Loaded(source.clone()),
        ContentHash::of(&source),
        Language::Kotlin,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file, sf);
    let original = item_tree(&db, sf).clone();
    let header = file_header(&db, sf);

    for (from, to) in [
        ("compute(1)", "compute(2, 3)"),
        ("1 + 2", "40 + 2"),
        ("lazy { 1 }", "lazy {\n        2\n    }"),
        ("field + 1", "field + 2"),
    ] {
        let edited: Arc<str> = source.replace(from, to).into();
        assert_ne!(edited, source, "{from}");
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
        assert_eq!(&original, item_tree(&db, sf), "{from}");
        assert!(Arc::ptr_eq(&header, &file_header(&db, sf)), "{from}");
    }

    // A declaration edit does change the tree.
    let changed: Arc<str> = source.replace("val a =", "val a: Int =").into();
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(changed.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&changed));
    assert_ne!(&original, item_tree(&db, sf));
}

#[test]
fn recovered_declarations_match_in_diet_and_full_parses() {
    // The class is still missing its closing brace in both documents.
    for (language, text) in [
        (
            Language::Java,
            "class C { void f() { int n = 1; } @Deprecated int g() { return 1; }",
        ),
        (
            Language::Kotlin,
            "class C { fun f() { val n = 1 }\n @Deprecated(\"old\") fun g(i: Int = 1) = i",
        ),
    ] {
        let mut db = setup_db();
        let (diet, _) = add(&mut db, 1, language, text);
        let file = db.lookup_file(diet.file).unwrap();
        let full = vlie_parse_queries::queries::full_cst(&db, file);
        assert!(!full.errors.is_empty(), "expected recovery in {text}");
        let tree = extract_item_tree(diet.file, &full.cst(), language);
        assert_eq!(tree, *diet, "{text}");
        let [vlie_item_tree::Item::Class(class)] = &tree.items[..] else {
            panic!("expected a class in {text}");
        };
        assert_eq!(class.members.len(), 2, "{text}");
    }
}

#[test]
fn item_tree_body_edit_no_change() {
    let mut db = setup_db();
    let (tree1, spans1) = add(&mut db, 6, Language::Java, &java_file("", "int x = 1;"));
    // The edit changes the first body's length, so every declaration
    // after it moves.
    let (tree2, spans2) = edit(
        &mut db,
        6,
        &java_file(
            "",
            "int x = 1;\n    String longer = \"a body twice as long\"; x++;",
        ),
    );
    assert_eq!(
        tree1, tree2,
        "a length-changing body edit leaves the item tree equal"
    );
    assert_eq!(spans1, spans2, "imports above the body stay where they are");
}

#[test]
fn item_tree_trivia_edit_before_declarations_no_change() {
    let mut db = setup_db();
    let (tree1, spans1) = add(&mut db, 14, Language::Java, &java_file("", "int x = 1;"));
    // A comment above the package shifts every offset in the file,
    // imports included.
    let (tree2, spans2) = edit(
        &mut db,
        14,
        &java_file("/* a license header */\n\n", "int x = 1;"),
    );
    assert_eq!(tree1, tree2, "a trivia edit leaves the item tree equal");
    assert_ne!(
        spans1, spans2,
        "the imports moved, which only their spans record"
    );
    let shift = text_size::TextSize::of("/* a license header */\n\n");
    for (before, after) in spans1.iter().zip(spans2.iter()) {
        assert_eq!(after.span, before.span + shift);
        assert_eq!(after.selected_at, before.selected_at + shift);
    }
}

#[test]
fn item_tree_doc_comment_edit_no_change() {
    let mut db = setup_db();
    let (tree1, spans1) = add(&mut db, 17, Language::Java, &documented("", "", ""));
    let file = db.lookup_file(vlie_core::FileId::new(17)).unwrap();
    let header = file_header(&db, file);
    // Doc comments above the class and above its members change the
    // length of the file before every declaration, and the
    // declarations' positions with it.
    let (tree2, spans2) = edit(
        &mut db,
        17,
        &documented(
            "/** The class, with a much longer description. */",
            "/// A markdown line.\n  /// And another.",
            " Longer text.",
        ),
    );
    assert_eq!(
        tree1, tree2,
        "a comment-only edit leaves the item tree equal"
    );
    assert_eq!(spans1, spans2, "the imports sit above every comment");
    assert!(Arc::ptr_eq(&header, &file_header(&db, file)));
}

#[test]
fn item_tree_deprecated_doc_tag_edit_changes() {
    let mut db = setup_db();
    let (tree1, _) = add(&mut db, 18, Language::Java, &documented("", "", ""));
    let (tree2, _) = edit(&mut db, 18, &documented("", "", "\n * @deprecated Use f."));
    assert_ne!(tree1, tree2, "`@deprecated` toggles `DEPRECATED_BY_DOC`");
    let (tree3, _) = edit(&mut db, 18, &documented("", "", ""));
    assert_eq!(tree1, tree3);
}

#[test]
fn import_spans_pair_with_the_item_tree_imports() {
    let mut db = setup_db();
    let text = "package p;\n\
                import a.b.C;\n\
                import a.b.*;\n\
                import foo.;\n\
                import static a.b.C.m;\n\
                import static a.b.C.*;\n\
                import module java.base;\n";
    let (tree, spans) = add(&mut db, 15, Language::Java, text);
    // `import foo.;` names nothing, so neither holds it.
    assert_eq!(tree.imports.len(), 5);
    assert_eq!(spans.len(), tree.imports.len());
    let written: Vec<&str> = spans
        .iter()
        .map(|s| text[usize::from(s.span.start())..usize::from(s.span.end())].trim_start())
        .collect();
    assert_eq!(
        written,
        [
            "import a.b.C;",
            "import a.b.*;",
            "import static a.b.C.m;",
            "import static a.b.C.*;",
            "import module java.base;",
        ]
    );
    // javac reports at the `.` before a single-type import's last name.
    assert_eq!(&text[usize::from(spans[0].selected_at)..][..2], ".C");
    assert_eq!(spans[1].selected_at, spans[1].span.start());
    // It reports at the `.` before each class of the path it can't use.
    let selected = |index: usize| -> Vec<&str> {
        let dots = spans[index].selectors.iter();
        dots.map(|&dot| &text[usize::from(dot)..][..2]).collect()
    };
    assert_eq!(selected(0), [".b", ".C"]);
    assert_eq!(selected(1), [".b"]);
    assert_eq!(selected(2), [".b", ".C", ".m"]);
    assert_eq!(selected(4), [""; 0]);

    let kotlin = "package p\nimport a.b.C as D\nimport a.b.*\n";
    let (tree, spans) = add(&mut db, 16, Language::Kotlin, kotlin);
    assert_eq!(spans.len(), tree.imports.len());
    assert_eq!(spans.len(), 2);
    assert_eq!(
        kotlin[usize::from(spans[0].span.start())..usize::from(spans[0].span.end())].trim_start(),
        "import a.b.C as D"
    );
}

#[test]
fn java_package_import_and_declaration_names_share_translation() {
    use vlie_item_tree::{ImportItem, Item, Name};
    let mut db = setup_db();
    let text = r"package p.\u0073e\u200Blected;
import p.\u0073e\u200Blected.F\u006fo;
import static p.\u0073e\u200Blected.F\u006fo.f\u200Bo;
class F\u006fo { static int f\u200Bo; }
";
    let (tree, spans) = add(&mut db, 17, Language::Java, text);
    let path = [Name::new("p"), Name::new("selected"), Name::new("Foo")];
    assert_eq!(tree.package.as_ref().unwrap().segments(), &path[..2]);
    assert_eq!(
        tree.imports[0],
        ImportItem::Named {
            path: path.clone().into(),
            alias: None
        }
    );
    assert_eq!(
        tree.imports[1],
        ImportItem::StaticNamed {
            path: path.into(),
            alias: None,
            member: Name::new("fo")
        }
    );
    let Item::Class(class) = &tree.items[0] else {
        panic!("expected a class")
    };
    assert_eq!(class.name, Some(Name::new("Foo")));
    let selected = usize::from(spans[0].selected_at);
    assert_eq!(&text[selected..selected + r".F\u006fo".len()], r".F\u006fo");
    assert_eq!(spans.len(), tree.imports.len());
}

#[test]
fn item_tree_structural_edit_changes() {
    let mut db = setup_db();
    let file_id = vlie_core::FileId::new(7);
    let content1: Arc<str> = Arc::from("package com.example; public class Foo { int x; }");

    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::Loaded(content1.clone()),
        ContentHash::of(&content1),
        Language::Java,
        smol_str::SmolStr::default(),
    );
    db.insert_file(file_id, sf);

    let tree1 = item_tree(&db, db.lookup_file(file_id).unwrap()).clone();
    assert_eq!(tree1.items.len(), 1);

    let content2: Arc<str> = Arc::from("package com.example; public class Foo { int x; int y; }");
    let sf = db.lookup_file(file_id).unwrap();
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(content2.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&content2));

    let tree2 = item_tree(&db, db.lookup_file(file_id).unwrap()).clone();

    assert_ne!(tree1, tree2, "ItemTree should differ after structural edit");
}

#[test]
fn item_tree_kotlin_body_edit_no_change() {
    let mut db = setup_db();
    let (tree1, spans1) = add(&mut db, 8, Language::Kotlin, &kotlin_file("val x = 1", "1"));
    // Both a block body and an expression body change length, so every
    // declaration after them moves.
    let (tree2, spans2) = edit(
        &mut db,
        8,
        &kotlin_file(
            "val x = 1\n    val longer = \"a body twice as long\"\n    println(x)",
            "listOf(1, 2, 3).sum()",
        ),
    );
    assert_eq!(
        tree1, tree2,
        "a length-changing Kotlin body edit leaves the item tree equal"
    );
    assert_eq!(spans1, spans2, "imports above the body stay where they are");
}

#[test]
fn item_tree_replaces_unread_permits_clause_below_release_17() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, TargetVersions};

    let src = r#"
sealed class Shape permits Circle {}
final class Circle extends Shape {}
final class Square extends Shape {}
"#;
    let mut db = setup_db();
    let file_id = vlie_core::FileId::new(40);
    let sf = SourceFile::new(
        &db,
        file_id,
        vlie_salsa::SourceText::from(src),
        ContentHash::of(src),
        Language::Java,
        smol_str::SmolStr::new("/w/Shape.java"),
    );
    db.insert_file(file_id, sf);

    let permits_of = |db: &VlieDatabase| -> Vec<String> {
        let tree = item_tree(db, sf);
        let vlie_item_tree::Item::Class(shape) = &tree.items[0] else {
            panic!("expected Shape class");
        };
        shape
            .permits
            .iter()
            .map(|p| match p {
                vlie_item_tree::TypeRef::Named { name, .. } => name.as_str().to_string(),
                other => panic!("expected Named permit, got {other:?}"),
            })
            .collect()
    };

    // Release 16 on JDK 25: permits clause isn't parsed, so implied
    // subtypes of the compilation unit replace the written clause.
    let v16_on_25 = vlie_salsa::LanguageVersions::new(
        &db,
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.set_language_versions(v16_on_25);
    assert_eq!(permits_of(&db), vec!["Circle", "Square"]);

    // Release 16 on JDK 16 (compiler's own preview release): written
    // permits clause is parsed and preserved.
    let v16_on_16 = vlie_salsa::LanguageVersions::new(
        &db,
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V16,
            ..TargetVersions::default()
        },
    );
    db.set_language_versions(v16_on_16);
    assert_eq!(permits_of(&db), vec!["Circle"]);

    // Release 17 on JDK 25: written permits clause is parsed and preserved.
    let v17_on_25 = vlie_salsa::LanguageVersions::new(
        &db,
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V17,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.set_language_versions(v17_on_25);
    assert_eq!(permits_of(&db), vec!["Circle"]);
}
