// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_formatter::FormatOptions;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

use vlie_ide_completion::completion::{
    CompletionItem, CompletionKind, Completions, completion, override_insertion,
};

/// The completions where `text` writes `|`, beside the files `others`.
fn at(language: Language, others: &[&str], text: &str) -> (TestDb, SourceFile, Completions) {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let text = text.replace('|', "");
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object { public String toString(){return null;} \
         public final Class getClass(){return null;} }",
    );
    for other in others {
        db.add_file_lang(other, language);
    }
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    (db, file, found)
}

fn stubs(found: &Completions) -> Vec<&CompletionItem> {
    found.items.iter().filter(|i| i.stub.is_some()).collect()
}

fn signatures(found: &Completions) -> Vec<&str> {
    let mut out: Vec<&str> = stubs(found)
        .iter()
        .filter_map(|i| i.detail.as_deref())
        .collect();
    out.sort_unstable();
    out
}

/// The text of `text` after accepting the stub named `name`.
fn accept(language: Language, others: &[&str], text: &str, name: &str) -> String {
    let (db, file, found) = at(language, others, text);
    let item = stubs(&found)
        .into_iter()
        .find(|i| i.label == name)
        .unwrap_or_else(|| panic!("no {name} in {:?}", signatures(&found)));
    let insertion = override_insertion(
        db.db(),
        file,
        found.replace,
        item,
        &FormatOptions::default(),
    )
    .unwrap();
    let mut out = text.replace('|', "");
    let start = usize::from(item.remove.map_or(found.replace.start(), |r| r.start()));
    let line_start = out[..start].rfind('\n').map_or(0, |i| i + 1);
    let line = &out[line_start..start];
    let indent = &line[..line.len() - line.trim_start().len()];
    let placed = insertion.text.replace('\n', &format!("\n{indent}"));
    out.replace_range(start..usize::from(found.replace.end()), &placed);
    out
}

const JAVA_BASE: &str = "class Token {}\nabstract class Base<T> {\n    abstract String open(T value, int... rest);\n    public void kept() {}\n    public final void sealed() {}\n    static void shared() {}\n    private void hidden() {}\n    public void done() {}\n}\n";

/// REQ-8774: a Java member start offers the abstract and the concrete
/// inherited methods, and no final, static, private or already overridden one.
#[test]
fn java_member_start_offers_overridable_methods() {
    for member in ["|", "ope|", "public |", "@Deprecated\n    |"] {
        let text = format!(
            "class A extends Base<Token> {{\n    public void done() {{}}\n    {member}\n}}\n"
        );
        let (_db, _file, found) = at(Language::Java, &[JAVA_BASE], &text);
        let expected: &[&str] = if member == "ope|" {
            &["String open(Token value, int... rest)"]
        } else {
            &[
                "String open(Token value, int... rest)",
                "public String toString()",
                "public void kept()",
            ]
        };
        // A written `public` widens the package-private method.
        let expected: Vec<String> = expected
            .iter()
            .map(|s| match member {
                "public |" if !s.starts_with("public") => format!("public {s}"),
                _ => (*s).to_owned(),
            })
            .collect();
        assert_eq!(signatures(&found), expected, "{member}");
    }
}

/// REQ-8774: no stub goes inside a method body, a field's value or a
/// static or private member.
#[test]
fn java_offers_no_stub_outside_a_member_start() {
    for member in [
        "void f() { | }",
        "void f() { if (true) {} | }",
        "int x = |",
        "static |",
        "private |",
        "int |",
    ] {
        let text = format!("class A extends Base<Token> {{\n    {member}\n}}\n");
        let (_db, _file, found) = at(Language::Java, &[JAVA_BASE], &text);
        assert_eq!(signatures(&found), Vec::<&str>::new(), "{member}");
    }
}

#[test]
fn java_accepting_a_stub_writes_the_annotated_method() {
    assert_eq!(
        accept(
            Language::Java,
            &[JAVA_BASE],
            "class A extends Base<Token> {\n    ope|\n}\n",
            "open"
        ),
        "class A extends Base<Token> {\n    @Override\n    String open(Token value, int... rest) {\n        throw new UnsupportedOperationException();\n    }\n}\n"
    );
    assert_eq!(
        accept(
            Language::Java,
            &[JAVA_BASE],
            "class A extends Base<Token> {\n    @Override\n    public kep|\n}\n",
            "kept"
        ),
        "class A extends Base<Token> {\n    @Override\n    public void kept() {\n        super.kept();\n    }\n}\n"
    );
}

/// A type the class's file doesn't import is written qualified, and an
/// interface overrides with `default`.
#[test]
fn java_stub_types_need_no_import() {
    let others = [
        "package p; public class Token {}",
        "package q; import p.Token; public interface Source { Token next(Token after) throws Exception; }",
    ];
    assert_eq!(
        accept(
            Language::Java,
            &others,
            "import q.Source;\ninterface A extends Source {\n    nex|\n}\n",
            "next"
        ),
        "import q.Source;\ninterface A extends Source {\n    @Override\n    default p.Token next(p.Token after) throws Exception {\n        throw new UnsupportedOperationException();\n    }\n}\n"
    );
}

#[test]
fn java_anonymous_and_local_classes_offer_stubs() {
    for text in [
        "class A { Object o = new Base<Token>() {\n    ope|\n}; }",
        "class A { void f() { class L extends Base<Token> {\n    ope|\n} } }",
    ] {
        let (_db, _file, found) = at(Language::Java, &[JAVA_BASE], text);
        assert_eq!(
            signatures(&found),
            ["String open(Token value, int... rest)"],
            "{text}"
        );
    }
}

const KOTLIN_BASE: &str = "class Token\nabstract class Base<T> {\n    abstract fun open(value: T, vararg rest: Int): String\n    open fun kept() {}\n    fun sealed() {}\n    private fun hidden() {}\n    open fun done() {}\n    open val size: Int = 0\n    abstract var label: String\n    val fixed: Int = 1\n}\n";

/// REQ-8774: after `override`, Kotlin offers the open and abstract members
/// not yet overridden, and nothing else but the declaration keywords.
#[test]
fn kotlin_override_offers_open_and_abstract_members() {
    for (written, expected) in [
        (
            "override |",
            vec![
                "override fun kept()",
                "override fun open(value: Token, vararg rest: Int): String",
                "override fun toString(): String",
                "override val size: Int",
                "override var label: String",
            ],
        ),
        (
            "override fun |",
            vec![
                "override fun kept()",
                "override fun open(value: Token, vararg rest: Int): String",
                "override fun toString(): String",
            ],
        ),
        ("override val |", vec!["override val size: Int"]),
        (
            "override var |",
            vec!["override var label: String", "override var size: Int"],
        ),
        ("override fun kep|", vec!["override fun kept()"]),
    ] {
        let text = format!(
            "class A : Base<Token>() {{\n    override fun done() {{}}\n    {written}\n}}\n"
        );
        let (_db, _file, found) = at(Language::Kotlin, &[KOTLIN_BASE], &text);
        assert_eq!(signatures(&found), expected, "{written}");
        assert!(
            found
                .items
                .iter()
                .all(|i| i.stub.is_some() || i.kind == CompletionKind::Keyword),
            "{written}"
        );
    }
}

#[test]
fn kotlin_accepting_a_stub_replaces_what_was_written() {
    assert_eq!(
        accept(
            Language::Kotlin,
            &[KOTLIN_BASE],
            "class A : Base<Token>() {\n    override fun ope|\n}\n",
            "open"
        ),
        "class A : Base<Token>() {\n    override fun open(value: Token, vararg rest: Int): String {\n        TODO(\"Not yet implemented\")\n    }\n}\n"
    );
    assert_eq!(
        accept(
            Language::Kotlin,
            &[KOTLIN_BASE],
            "val a = object : Base<Token>() {\n    override kep|\n}\n",
            "kept"
        ),
        "val a = object : Base<Token>() {\n    override fun kept() {\n        super.kept()\n    }\n}\n"
    );
    assert_eq!(
        accept(
            Language::Kotlin,
            &[KOTLIN_BASE],
            "class A : Base<Token>() {\n    override siz|\n}\n",
            "size"
        ),
        "class A : Base<Token>() {\n    override val size: Int\n        get() = super.size\n}\n"
    );
}

/// Kotlin reads the members Java declares as open unless `final`.
#[test]
fn kotlin_overrides_a_java_method() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object { public String toString(){return null;} \
         public boolean equals(Object o){return false;} protected Object clone(){return null;} }",
    );
    db.add_java("package p; public interface Shape { Object area(int[] sides, Integer scale); }");
    let text = "import p.Shape\nclass Square : Shape {\n    override \n}\n";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let offset = TextSize::of(&text[..text.find("override ").unwrap() + "override ".len()]);
    let found = completion(db.db(), file, offset);
    assert_eq!(
        signatures(&found),
        [
            "override fun area(sides: IntArray, scale: Int?): Any",
            "override fun equals(o: Any?): Boolean",
            "override fun toString(): String",
        ]
    );
}

/// The signatures of the stubs offered where the Kotlin file `text` writes
/// `|`, with a JDK and the Kotlin standard library on the classpath; `None`
/// where the machine lacks one.
fn kotlin_library_signatures(text: &str) -> Option<Vec<String>> {
    let image = vlie_binary_archives::detect_jdk().path()?.to_path_buf();
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib()?;
    let mut db = TestDb::new();
    let jars = vec![
        vlie_salsa::JarEntry::new(image, [0x71; 16]),
        vlie_salsa::JarEntry::new(stdlib, [0x72; 16]),
    ];
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let file = db.add_kotlin(&text.replace('|', "")).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    Some(signatures(&found).into_iter().map(str::to_owned).collect())
}

/// The accessors of a compiled Kotlin property are no functions to Kotlin,
/// which overrides the property alone.
#[test]
fn kotlin_offers_a_compiled_property_without_its_accessors() {
    for (supertype, property, accessors) in [
        (
            "Lazy<String>",
            "override val value: String",
            vec!["getValue"],
        ),
        (
            "kotlin.coroutines.Continuation<String>",
            "override val context: kotlin.coroutines.CoroutineContext",
            vec!["getContext"],
        ),
        (
            "Map<String, Int>",
            "override val keys: Set<String>",
            vec!["getEntries", "getKeys", "getSize", "getValues", "obj"],
        ),
    ] {
        let text = format!("class C : {supertype} {{\n    override |\n}}\n");
        let Some(found) = kotlin_library_signatures(&text) else {
            return;
        };
        assert!(found.iter().any(|s| s == property), "{found:#?}");
        for accessor in accessors {
            assert!(!found.iter().any(|s| s.contains(accessor)), "{found:#?}");
        }
    }
}

/// Kotlin declares the members of the collections a Java class extends: a
/// property for `size()`, an element for the `Object` that Java looks up,
/// and `removeAt` for `remove(int)`.
#[test]
fn kotlin_overrides_the_members_of_a_java_collection() {
    for (supertype, expected, hidden) in [
        (
            "java.util.concurrent.BlockingQueue<String>",
            vec![
                "override val size: Int",
                "override fun remove(element: String): Boolean",
                "override fun contains(element: String): Boolean",
                "override fun containsAll(elements: Collection<String>): Boolean",
                "override fun add(element: String): Boolean",
                "override fun iterator(): MutableIterator<String>",
                "override fun remove(): String",
            ],
            vec!["size()", "o: Any", "Collection<*>"],
        ),
        (
            "java.util.LinkedHashMap<String, Int>()",
            vec![
                "override val size: Int",
                "override val keys: MutableSet<String>",
                "override val entries: MutableSet<MutableMap.MutableEntry<String, Int>>",
                "override fun get(key: String): Int?",
                "override fun put(key: String, value: Int): Int?",
                "override fun remove(key: String): Int?",
                "override fun containsValue(value: Int): Boolean",
            ],
            vec!["size()", "keySet", "entrySet", "key: Any", "values()"],
        ),
        (
            "java.util.ArrayList<String>()",
            vec![
                "override val size: Int",
                "override fun removeAt(index: Int): String",
                "override fun remove(element: String): Boolean",
                "override fun indexOf(element: String): Int",
            ],
            vec!["size()", "remove(index", "o: Any)"],
        ),
        (
            "java.util.concurrent.ConcurrentSkipListMap<String, Int>()",
            vec!["override val keys: java.util.NavigableSet<String>"],
            vec!["keySet", "MutableSet<String>"],
        ),
    ] {
        let text = format!("class C : {supertype} {{\n    override |\n}}\n");
        let Some(found) = kotlin_library_signatures(&text) else {
            return;
        };
        for signature in expected {
            assert!(
                found.iter().any(|s| s == signature),
                "{signature} in {found:#?}"
            );
        }
        for name in hidden {
            assert!(
                !found.iter().any(|s| s.contains(name)),
                "{name} in {found:#?}"
            );
        }
    }
}

/// A property that Kotlin sees in a Java method follows the keyword that is
/// written, and a member the class overrides isn't offered again.
#[test]
fn kotlin_offers_a_java_collection_member_once_and_where_it_fits() {
    let queue = |body: &str| {
        kotlin_library_signatures(&format!(
            "abstract class C : java.util.concurrent.BlockingQueue<String> {{\n{body}\n}}\n"
        ))
    };
    let (Some(property), Some(function), Some(own)) = (
        queue("    override val |"),
        queue("    override fun |"),
        queue(
            "    override val size: Int get() = 0\n    \
             override fun remove(element: String): Boolean = true\n    override |",
        ),
    ) else {
        return;
    };
    assert_eq!(property, ["override val size: Int"]);
    assert!(
        !function.iter().any(|s| s.contains("size")),
        "{function:#?}"
    );
    assert!(!own.iter().any(|s| s.contains("size")), "{own:#?}");
    assert!(
        !own.iter()
            .any(|s| s.starts_with("override fun remove(element")),
        "{own:#?}"
    );
    assert!(
        own.iter().any(|s| s == "override fun remove(): String"),
        "{own:#?}"
    );
}

fn named(language: Language, text: &str) -> Vec<String> {
    let (_db, _file, found) = at(language, &[], text);
    let mut out: Vec<String> = found
        .items
        .iter()
        .filter(|i| i.label.ends_with(" ="))
        .map(|i| i.insert.clone().unwrap())
        .collect();
    out.sort_unstable();
    out
}

/// Named arguments cover the parameters the call doesn't pass yet.
#[test]
fn kotlin_named_arguments_skip_passed_parameters() {
    const TARGET: &str = "fun move(x: Int, y: Int, fast: Boolean = false) {}\n";
    for (call, expected) in [
        ("move(|)", vec!["fast = ", "x = ", "y = "]),
        ("move(1, |)", vec!["fast = ", "y = "]),
        ("move(y = 1, |)", vec!["fast = ", "x = "]),
        ("move(1, fa|)", vec!["fast = "]),
        ("move(fa| = true, x = 1)", vec!["fast"]),
        ("move(1 + |)", vec![]),
    ] {
        let text = format!("{TARGET}fun f() {{ {call} }}\n");
        assert_eq!(named(Language::Kotlin, &text), expected, "{call}");
    }
    let constructor = "class P(val name: String, val age: Int)\nfun f() { P(age = 1, |) }\n";
    assert_eq!(named(Language::Kotlin, constructor), ["name = "]);
    let overloads =
        "class C { fun g(a: Int) {}\n fun g(b: String, c: Int) {}\n fun f() { this.g(|) } }\n";
    assert_eq!(named(Language::Kotlin, overloads), ["a = ", "b = ", "c = "]);
}

/// A Java method offers the names of the Kotlin function it overrides, and one
/// that overrides none offers no names.
#[test]
fn named_arguments_of_a_java_override_are_those_of_the_kotlin_function() {
    for (call, expected) in [
        ("Sub().f(|)", vec!["first =", "second ="]),
        ("Sub().f(first = 1, |)", vec!["second ="]),
        ("Sub().own(|)", vec![]),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin("open class Base { open fun f(first: Int, second: Int) {} }");
        db.add_java(
            "public class Sub extends Base { public void f(int x, int y) {} \
             public void own(int z) {} }",
        );
        let text = format!("fun use() {{ {call} }}");
        let at = u32::try_from(text.find('|').unwrap()).unwrap();
        let file = db.add_kotlin(&text.replacen('|', "", 1)).0;
        db.seal_workspace();
        let found = completion(db.db(), file, at.into());
        let mut names: Vec<_> = found
            .items
            .iter()
            .map(|item| item.label.as_str())
            .filter(|label| label.ends_with(" ="))
            .collect();
        names.sort_unstable();
        assert_eq!(names, expected, "{call}");
    }
}

/// Arguments bind to parameters as the compiler binds them: the ones after
/// the cursor, `vararg` elements and argument types included.
#[test]
fn kotlin_named_arguments_follow_the_argument_binding() {
    const TARGETS: &str = "fun v(vararg xs: Int, flag: Boolean = false) {}
\
         fun two(a: Int, b: Int) {}
\
         fun lambda(a: Int = 0, block: () -> Unit) {}
\
         fun <T> generic(value: T, count: Int) {}
\
         class C {\n fun g(a: Int, b: Int) {}\n fun g(a: String, c: Int) {}\n\
         fun h(a: Int) {}\n fun h(z: Int, a: Int) {} }\n";
    for (call, expected) in [
        ("v(1, 2, |)", vec!["flag = "]),
        ("two(|, 2)", vec!["a = "]),
        ("two(b = 1, |)", vec!["a = "]),
        ("lambda(|) {}", vec!["a = "]),
        ("generic(\"s\", |)", vec!["count = "]),
        ("C().g(\"s\", |)", vec!["c = "]),
        ("C().g(1, |)", vec!["b = "]),
        ("C().h(1, |)", vec!["a = "]),
        ("C().h(a = 1, |)", vec!["z = "]),
    ] {
        let text = format!("{TARGETS}fun f() {{ {call} }}\n");
        assert_eq!(named(Language::Kotlin, &text), expected, "{call}");
    }
}

/// `override var` implements an inherited `val` or `var`; `override val`
/// only a `val`.
#[test]
fn kotlin_property_mutability_follows_the_written_keyword() {
    const OTHERS: &str = "interface Shape { val name: String\n var size: String }\n";
    let found = |keyword: &str| {
        let text = format!("class Square : Shape {{\n    override {keyword} |\n}}\n");
        let (_db, _file, found) = at(Language::Kotlin, &[OTHERS], &text);
        signatures(&found)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(found("val"), ["override val name: String"]);
    assert_eq!(
        found("var"),
        ["override var name: String", "override var size: String"]
    );
}

/// No interface may implement a method of `Object` or `Any`.
#[test]
fn interfaces_offer_no_object_methods() {
    let java = "interface Named { String toString(); boolean equals(Object o); void run(); }\n";
    let text = "interface Other extends Named {\n    |\n}\n";
    let (_db, _file, found) = at(Language::Java, &[java], text);
    assert_eq!(signatures(&found), ["default void run()"]);
    let kotlin = "interface Named { override fun toString(): String\n fun run() }\n";
    let text = "interface Other : Named {\n    override |\n}\n";
    let (_db, _file, found) = at(Language::Kotlin, &[kotlin], text);
    assert_eq!(signatures(&found), ["override fun run()"]);
}

/// Without `java.lang.Object` on the classpath, `kotlin.Any`'s modeled
/// methods (`equals`, `hashCode`, `toString`) are still excluded from
/// Kotlin interface override completion.
#[test]
fn kotlin_interface_without_jdk_offers_no_any_methods() {
    let text = "interface Named { fun run() }\ninterface Other : Named {\n    override fun |\n}\n";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let text = text.replace('|', "");
    let mut db = TestDb::new();
    let file = db.add_kotlin(&text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    assert_eq!(signatures(&found), ["override fun run()"]);
}

/// The type arguments of enclosing classes and every bound stay.
#[test]
fn stubs_keep_qualified_generics_and_every_bound() {
    let java = "class Outer<T> { class Inner<U> {} }\n\
         abstract class Base { abstract Outer<String>.Inner<Outer<String>> make(); }\n";
    let (_db, _file, found) = at(
        Language::Java,
        &[java],
        "class A extends Base {\n    mak|\n}\n",
    );
    assert!(
        signatures(&found)[..]
            .iter()
            .any(|s| s.contains("Outer<String>.Inner<Outer<String>> make()")),
        "{:?}",
        signatures(&found)
    );
    let kotlin = "interface A\ninterface B\n\
         interface Base { fun <T> both(x: T): T where T : A, T : B }\n";
    let (_db, _file, found) = at(
        Language::Kotlin,
        &[kotlin],
        "class C : Base {\n    override fun |\n}\n",
    );
    assert_eq!(
        signatures(&found),
        [
            "override fun <T> both(x: T): T where T : A, T : B",
            "override fun toString(): String",
        ]
    );
}

/// Comments among the modifiers a stub replaces stay.
#[test]
fn accepting_keeps_comments_between_modifiers() {
    let java = accept(
        Language::Java,
        &[JAVA_BASE],
        "class A extends Base<Token> {\n    public /* why */ kep|\n}\n",
        "kept",
    );
    assert!(java.contains("/* why */\n    @Override"), "{java}");
    let kotlin = accept(
        Language::Kotlin,
        &["interface Shape { fun area(): Int }\n"],
        "class Square : Shape {\n    override /* why */ fun |\n}\n",
        "area",
    );
    assert!(
        kotlin.contains("/* why */\n    override fun area()"),
        "{kotlin}"
    );
}

/// The snippet is the formatted text with the statement selected, whatever
/// the settings.
#[test]
fn the_snippet_is_formatted_like_the_text() {
    let (db, file, found) = at(
        Language::Java,
        &[JAVA_BASE],
        "class A extends Base<Token> {\n    ope|\n}\n",
    );
    let item = stubs(&found)[0];
    for options in [
        FormatOptions::default(),
        FormatOptions {
            line_width: 40,
            indent_width: 2,
            ..FormatOptions::default()
        },
    ] {
        let insertion = override_insertion(db.db(), file, found.replace, item, &options).unwrap();
        let at = insertion.snippet.find("${0:").unwrap();
        let close = at + insertion.snippet[at..].find(";}").unwrap() + 1;
        let mut plain = insertion.snippet.clone();
        plain.replace_range(close..=close, "");
        plain.replace_range(at..at + 4, "");
        assert_eq!(
            plain.replace("\\}", "}"),
            insertion.text,
            "{}",
            insertion.snippet
        );
    }
}

/// A Kotlin class's interfaces count wherever its supertype list writes them.
#[test]
fn kotlin_offers_the_members_of_an_interface_written_first() {
    const OTHERS: &str =
        "interface Shape { fun area(): Int\n val name: String }\nopen class Base\n";
    for supertypes in ["Shape", "Shape, Base()", "Base(), Shape"] {
        let text = format!("class Square : {supertypes} {{\n    override |\n}}\n");
        let (_db, _file, found) = at(Language::Kotlin, &[OTHERS], &text);
        assert_eq!(
            signatures(&found),
            [
                "override fun area(): Int",
                "override fun toString(): String",
                "override val name: String",
            ],
            "{supertypes}"
        );
    }
}

/// REQ-8774: what a string or a value before the member spells is no part of
/// its declaration.
#[test]
fn kotlin_override_follows_a_value_that_looks_like_a_declaration() {
    for value in ["\"(\"", "\"}\"", "\"${1}\"", "actual"] {
        let text = format!(
            "class A(actual: Int) : Base<Token>() {{\n    val s = {value}\n    override kep|\n}}\n"
        );
        assert_eq!(
            accept(Language::Kotlin, &[KOTLIN_BASE], &text, "kept"),
            text.replace(
                "override kep|",
                "override fun kept() {\n        super.kept()\n    }"
            ),
        );
    }
}
