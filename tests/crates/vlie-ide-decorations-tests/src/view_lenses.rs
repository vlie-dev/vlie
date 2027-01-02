// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_ide_decorations::lenses::{LensKind, code_lenses, lens_targets, lens_targets_shared};
use vlie_salsa::{SourceFile, TestDb};

fn lenses_of(db: &TestDb, file: SourceFile) -> Vec<(String, LensKind)> {
    let text = file.content(db.db());
    code_lenses(db.db(), file)
        .into_iter()
        .map(|lens| {
            (
                text[std::ops::Range::<usize>::from(lens.range)].to_owned(),
                lens.kind,
            )
        })
        .collect()
}

#[test]
fn reference_lenses_reuse_exact_targets_and_refresh_edited_uses() {
    let mut db = TestDb::new();
    let (api, _) = db.add_java("public class Api { public int value() { return 1; } }");
    let text = "fun call(a: Api) = a.value()";
    let (user, _) = db.add_kotlin(text);
    db.seal_workspace();
    let lens = code_lenses(db.db(), api)
        .into_iter()
        .find(|lens| lens.kind == LensKind::References && lens.symbol.key.contains("#value"))
        .unwrap();
    let read = |db: &TestDb| lens_targets_shared(db.db(), &lens.symbol, lens.kind);
    let first = read(&db);
    assert_eq!(first.len(), 1);
    assert!(Arc::ptr_eq(&first, &read(&db)));
    db.set_file_text(user, &format!("// comment\n{text}"));
    let edited = read(&db);
    assert_eq!(edited.len(), 1);
    assert_eq!(
        edited[0].1.start(),
        first[0].1.start() + rowan::TextSize::of("// comment\n")
    );
    assert!(Arc::ptr_eq(&edited, &read(&db)));
    db.set_file_text(user, "fun call(a: Api) = 0");
    assert!(read(&db).is_empty());
}

/// REQ-9837, REQ-9939: every declaration gets a references lens, and an
/// interface and its method an implementations lens, in Java.
#[test]
fn java_declarations_get_their_lenses() {
    let text = "interface Shape { double area(); }\nclass Square implements Shape {\n  int side;\n  public double area() { return side * side; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    use LensKind::{Implementations as I, References as R};
    assert_eq!(
        lenses_of(&db, file),
        [
            ("Shape".to_owned(), R),
            ("Shape".to_owned(), I),
            ("area".to_owned(), R),
            ("area".to_owned(), I),
            ("Square".to_owned(), R),
            ("side".to_owned(), R),
            ("area".to_owned(), R),
        ]
    );
    let shape = code_lenses(db.db(), file).swap_remove(1);
    let found = lens_targets(db.db(), &shape.symbol, shape.kind);
    assert_eq!(found.len(), 1, "Square implements Shape: {found:?}");
}

/// The names that carry an implementations lens in `text`.
fn implementable_names(db: &TestDb, file: SourceFile) -> Vec<String> {
    lenses_of(db, file)
        .into_iter()
        .filter(|(_, kind)| *kind == LensKind::Implementations)
        .map(|(name, _)| name)
        .collect()
}

/// BUG-0922: a constructor, a record and a record's component each get
/// a references lens (REQ-9837).
#[test]
fn constructors_records_and_components_get_lenses() {
    let text = "final class Box {\n  Box() {}\n}\nrecord Pt(int x) {}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let named: Vec<String> = lenses_of(&db, file)
        .into_iter()
        .filter(|(_, kind)| *kind == LensKind::References)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(named, ["Box", "Box", "Pt", "x"]);
}

/// A Kotlin constructor gets a references lens at its `constructor`
/// keyword, counting its own calls; one without the keyword has the
/// class's name alone, whose lens counts its calls already.
#[test]
fn a_kotlin_constructor_has_a_lens_at_its_keyword() {
    let text = "class Box(val n: Int) {\n  constructor(b: Box) : this(b.n)\n}\n\
                    class Pt private constructor(p: Pt)\nfun f(b: Box) = Box(b)\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let named: Vec<String> = lenses_of(&db, file)
        .into_iter()
        .filter(|(_, kind)| *kind == LensKind::References)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(named, ["Box", "n", "constructor", "Pt", "constructor", "f"]);
    let secondary = &code_lenses(db.db(), file)[2];
    let counted = lens_targets(db.db(), &secondary.symbol, secondary.kind);
    assert_eq!(counted.len(), 1, "{counted:?}");

    let text = "class One(val n: Int)\nfun g() = One(1)\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let class = &code_lenses(db.db(), file)[0];
    let counted = lens_targets(db.db(), &class.symbol, class.kind);
    assert_eq!(counted.len(), 1, "{counted:?}");
}

/// REQ-9939: a Java class or method that isn't `final` gets an
/// implementations lens when something overrides it, and none when
/// nothing does or it can't be overridden.
#[test]
fn java_overridden_declarations_get_implementations_lenses() {
    let text = "class Base {\n  void run() {}\n  void stay() {}\n  final void fixed() {}\n}\nclass Sub extends Base {\n  void run() {}\n}\nfinal class Done {\n  void run() {}\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(implementable_names(&db, file), ["Base", "run"]);
}

/// #797: a Java getter overrides the Kotlin property whose name it
/// projects to, and a Java setter a `var`'s, so an open property a Java
/// subclass overrides that way gets an implementations lens that finds
/// them; a private getter overrides nothing.
#[test]
fn a_java_accessor_implements_a_kotlin_property() {
    let kotlin = "package p\n\nopen class Base {\n    open val name: String = \"b\"\n    open var size: Int = 0\n    open val hidden: Int = 0\n}\n";
    let java = "package p;\n\nclass Sub extends Base {\n    @Override public String getName() { return \"s\"; }\n    @Override public void setSize(int size) {}\n    private int getHidden() { return 1; }\n}\n";
    let mut db = TestDb::new();
    let file = db
        .add_file_at("src/p/Base.kt", kotlin, vlie_salsa::Language::Kotlin)
        .0;
    db.add_file_at("src/p/Sub.java", java, vlie_salsa::Language::Java);
    db.seal_workspace();
    let lens_of = |property: &str| {
        code_lenses(db.db(), file).into_iter().find(|lens| {
            lens.kind == LensKind::Implementations
                && &kotlin[std::ops::Range::<usize>::from(lens.range)] == property
        })
    };
    for property in ["name", "size"] {
        let lens =
            lens_of(property).unwrap_or_else(|| panic!("{property}: {:?}", lenses_of(&db, file)));
        assert_eq!(
            lens_targets(db.db(), &lens.symbol, lens.kind).len(),
            1,
            "{property}"
        );
    }
    assert!(lens_of("hidden").is_none(), "{:?}", lenses_of(&db, file));
}

/// REQ-9939, #797: a Kotlin property overrides as a method does, so an
/// abstract one gets an implementations lens and its override is found,
/// an open one nobody overrides gets none, and a top-level function gets
/// a references lens.
#[test]
fn kotlin_properties_and_top_level_functions_get_their_lenses() {
    let text = "abstract class Shape {\n    abstract val sides: Int\n}\nclass Square : Shape() {\n    override val sides = 4\n}\nopen class Base {\n    open val n = 1\n}\nfun top() = 1\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(implementable_names(&db, file), ["Shape", "sides"]);
    let sides = code_lenses(db.db(), file)
        .into_iter()
        .find(|lens| {
            lens.kind == LensKind::Implementations
                && &text[std::ops::Range::<usize>::from(lens.range)] == "sides"
        })
        .unwrap();
    let found = lens_targets(db.db(), &sides.symbol, sides.kind);
    assert_eq!(found.len(), 1, "Square overrides sides: {found:?}");
    let referenced: Vec<String> = lenses_of(&db, file)
        .into_iter()
        .filter(|(_, kind)| *kind == LensKind::References)
        .map(|(name, _)| name)
        .collect();
    assert!(referenced.contains(&"top".to_owned()), "{referenced:?}");
}

/// REQ-9837, REQ-9939: in Kotlin, an abstract class and member always
/// get an implementations lens, an `open` one when something overrides
/// it, and a final one never.
#[test]
fn kotlin_overridable_declarations_get_implementations_lenses() {
    let text = "abstract class Shape {\n    abstract fun area(): Int\n}\nopen class Base {\n    open fun run() {}\n    open fun idle() {}\n    fun stay() {}\n    val name = \"b\"\n}\nclass Sub : Base() {\n    override fun run() {}\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        implementable_names(&db, file),
        ["Shape", "area", "Base", "run"]
    );
    let references = lenses_of(&db, file)
        .into_iter()
        .filter(|(_, kind)| *kind == LensKind::References)
        .count();
    assert_eq!(
        references, 9,
        "Shape, area, Base, run, idle, stay, name, Sub, run"
    );
}

/// The body of an enum constant overrides the methods of its enum, so
/// the enum and each method that one overrides get an implementations
/// lens; a final method never gets one.
#[test]
fn an_enum_with_constant_bodies_gets_implementations_lenses() {
    let java = "enum E {\n  A { void f() {} void g() {} }, B { void f() {} };\n  abstract void f();\n  void g() {}\n  void h() {}\n  final void i() {}\n}\nenum Plain { C; void f() {} }\n";
    let kotlin = "enum class E {\n  A { override fun f() {}\n override fun g() {} }, B { override fun f() {} };\n  abstract fun f()\n  open fun g() {}\n  open fun h() {}\n  fun i() {}\n}\nenum class Plain { C; open fun f() {} }\n";
    for (text, language) in [
        (java, vlie_salsa::Language::Java),
        (kotlin, vlie_salsa::Language::Kotlin),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        assert_eq!(implementable_names(&db, file), ["E", "f", "g"], "{text}");
        let counts: Vec<usize> = code_lenses(db.db(), file)
            .iter()
            .filter(|lens| lens.kind == LensKind::Implementations)
            .map(|lens| lens_targets(db.db(), &lens.symbol, lens.kind).len())
            .collect();
        assert_eq!(counts, [2, 2, 1], "{text}");
    }
}

#[test]
fn zero_reference_results_are_cached_and_revalidated_when_a_use_appears() {
    let source = "class A { void target() {} void source() {} }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let lens = code_lenses(db.db(), file)
        .into_iter()
        .find(|lens| lens.kind == LensKind::References && &source[lens.range] == "target")
        .unwrap();
    let read = |db: &TestDb| lens_targets_shared(db.db(), &lens.symbol, lens.kind);
    let absent = read(&db);
    assert!(absent.is_empty());
    assert!(Arc::ptr_eq(&absent, &read(&db)));
    let edited = "class A { void target() {} void source() { target(); } }";
    db.set_file_text(file, edited);
    let present = read(&db);
    assert_eq!(present.len(), 1);
    assert_eq!(&edited[present[0].1], "target");
    assert!(!Arc::ptr_eq(&absent, &present));
    assert!(Arc::ptr_eq(&present, &read(&db)));
    db.set_file_text(file, source);
    let absent_again = read(&db);
    assert!(absent_again.is_empty());
    assert!(Arc::ptr_eq(&absent_again, &read(&db)));
}

#[test]
fn removed_lens_symbols_and_implementation_requests_for_them_return_no_targets() {
    let source =
        "interface Shape { void draw(); } class Box implements Shape { public void draw() {} }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let symbol = code_lenses(db.db(), file)
        .into_iter()
        .find(|lens| lens.kind == LensKind::Implementations && &source[lens.range] == "Shape")
        .unwrap()
        .symbol;
    assert_eq!(
        lens_targets(db.db(), &symbol, LensKind::Implementations).len(),
        1
    );
    assert_eq!(
        lens_targets(db.db(), &symbol, LensKind::References).len(),
        1
    );
    db.set_file_text(file, "interface Figure {} class Box implements Figure {}");
    for kind in [LensKind::References, LensKind::Implementations] {
        assert!(lens_targets(db.db(), &symbol, kind).is_empty());
    }
}

#[test]
fn interface_private_and_static_methods_get_references_but_no_implementation_lens() {
    let source = "interface Contract { void required(); default void optional() {} static void utility() {} private void hidden() {} }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let found = lenses_of(&db, file);
    for name in ["Contract", "required", "optional"] {
        assert!(found.contains(&(name.into(), LensKind::References)));
        assert!(found.contains(&(name.into(), LensKind::Implementations)));
    }
    for name in ["utility", "hidden"] {
        assert!(found.contains(&(name.into(), LensKind::References)));
        assert!(!found.contains(&(name.into(), LensKind::Implementations)));
    }
    for lens in code_lenses(db.db(), file)
        .iter()
        .filter(|lens| lens.kind == LensKind::Implementations)
    {
        assert!(lens_targets(db.db(), &lens.symbol, lens.kind).is_empty());
    }
}
