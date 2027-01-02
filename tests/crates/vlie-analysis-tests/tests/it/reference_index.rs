// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_references::references::{ReferenceKind, file_references};
use vlie_hir_queries::DefKind;
use vlie_salsa::TestDb;

#[test]
fn shared_index_resolves_javadoc_references_to_declarations() {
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
    let offset = rowan::TextSize::try_from(text.find("member(int a)").unwrap()).unwrap();
    let member =
        vlie_analysis_symbols::navigation::symbol_at(db, file, offset).expect("member declaration");
    assert!(index.of(&member).is_empty());
    assert_eq!(
        index
            .documentation_of(&member)
            .iter()
            .map(|range| &text[*range])
            .collect::<Vec<_>>(),
        ["Holder#member(int)", "#member", "Holder#member(int)"]
    );
}

/// Checks the documentation uses that the index of the file `text` holds of
/// the symbol declared at each needle.
fn assert_documented(language: vlie_core::Language, text: &str, expected: &[(&str, &[&str])]) {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_lang(text, language);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    for (declaration, uses) in expected {
        let offset = text.find(declaration).expect("the declaration is written");
        let offset = rowan::TextSize::try_from(offset).unwrap();
        // The name of a local class is known by the class alone.
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, file, offset)
            .or_else(|| {
                vlie_analysis_symbols::body_classes::body_class_at(db, file, offset)
                    .map(DefKind::Type)
            })
            .unwrap_or_else(|| panic!("no symbol is declared at {declaration}"));
        let found = index.documentation_of(&symbol).iter();
        let found: Vec<&str> = found.map(|range| &text[*range]).collect();
        assert_eq!(found, *uses, "{declaration}");
    }
}

/// A KDoc link with parameter types is a use of the overload that takes
/// them, and of no other.
#[test]
fn a_kdoc_link_with_parameter_types_is_a_use_of_its_overload() {
    assert_documented(
        vlie_core::Language::Kotlin,
        "package p
class Left
class Right
fun topLevel(left: Left) {}
fun topLevel(right: Right) {}
class K {
    fun f(left: Left) {}
    fun f(right: Right) {}
    fun f(other: K) {}
    /** [f(Right)] [K.f(Right)] [f] [topLevel(Right)] [topLevel(K)] [f(Left, Left)] */
    fun g() {}
}",
        &[
            ("topLevel(left", &[]),
            ("topLevel(right", &["topLevel(Right)"]),
            ("f(left", &["f"]),
            ("f(right", &["f(Right)", "K.f(Right)"]),
            ("f(other", &[]),
        ],
    );
}

/// So is a Javadoc reference to a member of a class that a body declares.
#[test]
fn a_javadoc_reference_to_a_member_of_a_local_class_is_a_use_of_it() {
    assert_documented(
        vlie_core::Language::Java,
        "class A {
    void m() {
        class In {
            int q;
            void r(int a) {}
            void r(String b) {}
        }
        class Use {
            /** {@link In} {@link In#q} {@link In#r(String)} {@link In#gone} */
            int x;
        }
    }
}",
        &[
            ("In {", &["In"]),
            ("q;", &["In#q"]),
            ("r(int", &[]),
            ("r(String b", &["In#r(String)"]),
        ],
    );
}

/// REQ-1332: `uses` and `provides ... with` name types (JLS 7.7.3, 7.7.4),
/// written in full or imported, and the packages that qualify them.
#[test]
fn a_module_directive_references_the_types_it_names() {
    let mut db = TestDb::new();
    let types = "package p;\npublic interface A {}\n";
    let (types_file, _) = db.add_file_at("p/A.java", types, vlie_core::Language::Java);
    db.add_file_at(
        "p/B.java",
        "package p;\npublic class B implements A {}\n",
        vlie_core::Language::Java,
    );
    let text = "import p.A;\nmodule m {\n    exports p to x, p;\n    uses p.A;\n    \
                uses A;\n    provides p.A with p.B, p.B;\n}\n";
    let (module, _) = db.add_file_at("module-info.java", text, vlie_core::Language::Java);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, module);
    let offset = rowan::TextSize::try_from(types.find("A {").unwrap()).unwrap();
    let a = vlie_analysis_symbols::navigation::symbol_at(db, types_file, offset)
        .expect("the declaration of A");
    let kinds: Vec<_> = index.of(&a).iter().map(|&(_, kind)| kind).collect();
    use ReferenceKind::{Import, TypeRef};
    assert_eq!(kinds, [Import, TypeRef, TypeRef, TypeRef]);
    for &(range, _) in index.of(&a) {
        assert_eq!(&text[range], "A");
        let named = vlie_analysis_symbols::navigation::symbol_at(db, module, range.start());
        assert!(named == Some(a), "{range:?}");
    }
    let packages = index
        .iter()
        .filter(|(symbol, _)| matches!(symbol, DefKind::Package(_)))
        .map(|(_, uses)| uses.len())
        .sum::<usize>();
    // Of the import, of `uses p.A`, and of the three names of `provides`.
    assert_eq!(packages, 5);
}

/// REQ-1332: a static import names the member its class inherits (JLS 7.5.3),
/// each overload of it and a member type too, and a Kotlin import does so for
/// a Java class. A use by an import on demand names it as well.
#[test]
fn an_import_references_the_statics_its_class_inherits() {
    use vlie_core::Language::{Java, Kotlin};
    let above = "package p;\npublic class A {\n    public static int bar;\n    \
                 public static void run() {}\n    public static void run(int i) {}\n    \
                 public static class Inner {}\n    public void own() {}\n    \
                 static int near;\n    public static int below;\n}\n";
    let below = "package p;\npublic class B extends A {\n    public static int below;\n}\n";
    let named = "import static p.B.bar;\nimport static p.B.run;\nimport static p.B.Inner;\n\
                 import static p.B.own;\nimport static p.B.near;\nimport static p.B.below;\n\
                 class C {}\n";
    let all = "import static p.B.*;\nclass D {\n    int d = bar;\n    Object o = new Inner();\n}\n";
    let kotlin = "import p.B.bar\nimport p.B.run\nimport p.B.own\nval c = 1\n";
    let mut db = TestDb::new();
    let (declaring, _) = db.add_file_at("p/A.java", above, Java);
    db.add_file_at("p/B.java", below, Java);
    let (named_file, _) = db.add_file_at("C.java", named, Java);
    let (all_file, _) = db.add_file_at("D.java", all, Java);
    let (kotlin_file, _) = db.add_file_at("c.kt", kotlin, Kotlin);
    db.seal_workspace();
    let db = db.db();
    let used = |file, text: &str, declared: &str| {
        let offset = rowan::TextSize::try_from(above.find(declared).unwrap()).unwrap();
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, declaring, offset)
            .expect("a declaration");
        let index = file_references(db, file);
        let uses = index.of(&symbol).iter();
        uses.map(|&(range, _)| text[range].to_owned())
            .collect::<Vec<_>>()
    };
    for (declared, name) in [
        ("bar;", "bar"),
        ("run()", "run"),
        ("run(int", "run"),
        ("Inner", "Inner"),
    ] {
        assert_eq!(used(named_file, named, declared), [name], "{declared}");
    }
    // An instance method and what the package can't use are no statics to
    // import, and a field hides the one above it.
    for declared in ["own", "near", "below"] {
        assert!(used(named_file, named, declared).is_empty(), "{declared}");
    }
    assert_eq!(used(all_file, all, "bar;"), ["bar"]);
    assert_eq!(used(all_file, all, "Inner"), ["Inner"]);
    for (declared, uses) in [("bar;", 1), ("run()", 1), ("run(int", 1), ("own", 0)] {
        let found = used(kotlin_file, kotlin, declared);
        assert_eq!(found.len(), uses, "{declared} in Kotlin: {found:?}");
    }
}

/// REQ-1332, JLS 7.5.3: an import from a class names a static of it and no
/// instance member, own or inherited, although the name is one. A Kotlin
/// object holds its members itself, so an import names each of them.
#[test]
fn an_import_from_a_class_references_none_of_its_instance_members() {
    use vlie_core::Language::{Java, Kotlin};
    let above = "package p;\npublic class A {\n    public static void run() {}\n    \
                 public static int bar;\n    public void run(String above) {}\n}\n";
    let below = "package p;\npublic class B extends A {\n    public void run(int own) {}\n    \
                 public static void run(long own) {}\n}\n";
    let field = "package p;\npublic class F extends A {\n    public int bar;\n}\n";
    let objects = "package p\nopen class Up { fun up() {} }\n\
                   object O : Up() {\n    fun item() {}\n    @JvmStatic fun fixed() {}\n}\n\
                   class K {\n    fun act() {}\n    val held = 1\n    \
                   companion object { @JvmStatic fun made() {}\n const val LIMIT = 1 }\n}\n";
    let mut db = TestDb::new();
    let sources = [
        ("p/A.java", above, Java),
        ("p/B.java", below, Java),
        ("p/F.java", field, Java),
        ("p/o.kt", objects, Kotlin),
        (
            "J.java",
            "import static p.B.run;\nimport static p.F.bar;\nimport static p.O.item;\n\
             import static p.O.fixed;\nimport static p.K.act;\nimport static p.K.getHeld;\n\
             import static p.K.made;\nimport static p.K.LIMIT;\nclass J {}\n",
            Java,
        ),
        (
            "k.kt",
            "import p.B.run\nimport p.F.bar\nimport p.O.item\nimport p.O.up\n\
             import p.O.fixed\nimport p.K.act\nimport p.K.held\nimport p.K.Companion.made\n\
             import p.K.Companion.LIMIT\nval k = 1\n",
            Kotlin,
        ),
    ];
    let files = sources.map(|(path, text, language)| db.add_file_at(path, text, language).0);
    db.seal_workspace();
    let db = db.db();
    for (declaring, declared, java, kotlin) in [
        (0, "run()", 1, 1),
        (0, "run(String", 0, 0),
        (1, "run(int", 0, 0),
        (1, "run(long", 1, 1),
        // The instance field of `F` hides the static one above it.
        (0, "bar", 0, 0),
        (2, "bar", 0, 0),
        (3, "item", 0, 1),
        (3, "up()", 0, 1),
        (3, "fixed", 1, 1),
        (3, "act", 0, 0),
        (3, "held", 0, 0),
        (3, "made", 1, 1),
        (3, "LIMIT", 1, 1),
    ] {
        let offset = sources[declaring].1.find(declared).unwrap();
        let offset = rowan::TextSize::try_from(offset).unwrap();
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, files[declaring], offset);
        let symbol = symbol.expect("a declaration");
        let uses = |file| file_references(db, file).of(&symbol).len();
        assert_eq!(
            (uses(files[4]), uses(files[5])),
            (java, kotlin),
            "{declared}"
        );
    }
}

/// The uses of a constructor name its class, so a constructor invocation,
/// which writes a keyword, is none in any form. Rename replaces every use.
#[test]
fn the_keyword_of_a_constructor_invocation_is_no_use_of_a_name() {
    for call in [
        "super(1)",
        "<String>super(1)",
        "outer.super(1)",
        "outer.<String>super(1)",
    ] {
        let text = format!(
            "class Outer {{ class In {{ <T> In(int n) {{}} }}\n    \
             class Sub extends In {{ Sub(Outer outer) {{ {call}; }} }}\n    \
             In make() {{ return new In(2); }} }}",
        );
        let (mut db, file) = TestDb::single_java(&text);
        db.seal_workspace();
        let db = db.db();
        let offset = |needle: &str| rowan::TextSize::try_from(text.find(needle).unwrap()).unwrap();
        let constructor =
            vlie_analysis_symbols::navigation::symbol_at(db, file, offset("In(int n)")).unwrap();
        let index = file_references(db, file);
        let uses: Vec<_> = index
            .of(&constructor)
            .iter()
            .map(|(range, _)| range.start())
            .collect();
        assert_eq!(uses, [offset("In(2)")], "{call}");
    }
}
