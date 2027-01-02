// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source text of the stubs completion offers for inherited members.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_test_mocks::TestDb;

use vlie_ide_completion::completion::completion;

/// The JDK types the declarations under test name.
const JDK: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public final class String implements CharSequence {}",
    "package java.lang; public interface CharSequence {}",
    "package java.lang; public final class Integer {}",
    "package java.lang; public final class Class<T> {}",
    "package java.lang; public interface Comparable<T> {}",
    "package java.lang; public abstract class Enum<E extends Enum<E>> {}",
    "package java.lang.annotation; public interface Annotation {}",
    "package java.util; public interface Collection<E> {}",
    "package java.util; public interface List<E> extends Collection<E> {}",
    "package java.util; public interface ListIterator<E> {}",
    "package java.util; public interface Map<K, V> { interface Entry<K, V> {} }",
];

fn stubs_in(mut db: TestDb, language: Language, text: &str) -> Vec<String> {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let file = db.add_file_lang(&text.replace('|', ""), language).0;
    db.seal_workspace();
    let mut out: Vec<String> = completion(db.db(), file, offset)
        .items
        .iter()
        .filter(|item| !["equals", "hashCode", "toString"].contains(&item.label.as_str()))
        .filter_map(|item| Some(item.stub.as_ref()?.text("    ")))
        .collect();
    out.sort_unstable();
    out
}

/// The stubs offered at `|` in `text`, sorted, without those of `Object`.
fn stubs(others: &[(Language, &str)], language: Language, text: &str) -> Vec<String> {
    let mut db = TestDb::new();
    for source in JDK {
        db.add_java(source);
    }
    for (language, source) in others {
        db.add_file_lang(source, *language);
    }
    stubs_in(db, language, text)
}

/// The same with a JDK and the Kotlin standard library on the classpath;
/// `None` where the machine lacks one.
fn library_stubs(language: Language, text: &str) -> Option<Vec<String>> {
    let image = vlie_binary_archives::detect_jdk().path()?.to_path_buf();
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib()?;
    let mut db = TestDb::new();
    let jars = vec![
        vlie_salsa::JarEntry::new(image, [0x61; 16]),
        vlie_salsa::JarEntry::new(stdlib, [0x62; 16]),
    ];
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    Some(stubs_in(db, language, text))
}

/// `signature` with the body of an override that has nothing to call.
fn unimplemented(language: Language, signature: &str) -> String {
    match language {
        Java => {
            format!("@Override\n{signature} {{\n    throw new UnsupportedOperationException();\n}}")
        }
        _ => format!("{signature} {{\n    TODO(\"Not yet implemented\")\n}}"),
    }
}

/// The class `C` of `language` that extends `base` offers exactly the
/// overrides `expected`, each without an implementation to call.
#[track_caller]
fn offers(declared: (Language, &str), language: Language, class: &str, expected: &[&str]) {
    let expected: Vec<String> = expected
        .iter()
        .map(|signature| unimplemented(language, signature))
        .collect();
    assert_eq!(stubs(&[declared], language, class), expected);
}

#[test]
fn a_kotlin_extension_property_keeps_its_receiver_and_type_parameters() {
    let base = "interface S {\n    val String.width: Int\n    var <T : Any> List<T>.top: T\n}\n";
    assert_eq!(
        stubs(
            &[(Kotlin, base)],
            Kotlin,
            "class C : S {\n    override |\n}\n"
        ),
        [
            "override val String.width: Int\n    get() = TODO(\"Not yet implemented\")",
            "override var <T : Any> List<T>.top: T\n    get() = TODO(\"Not yet implemented\")\n    \
             set(value) { TODO(\"Not yet implemented\") }",
        ]
    );
}

#[test]
fn a_kotlin_member_keeps_its_context_parameters() {
    let base = "class A\ninterface S {\n    context(a: A) fun f(): Int\n    \
                context(a: A) val p: Int\n}\n";
    assert_eq!(
        stubs(
            &[(Kotlin, base)],
            Kotlin,
            "class C : S {\n    override |\n}\n"
        ),
        [
            "context(a: A)\noverride fun f(): Int {\n    TODO(\"Not yet implemented\")\n}",
            "context(a: A)\noverride val p: Int\n    get() = TODO(\"Not yet implemented\")",
        ]
    );
}

#[test]
fn kotlin_names_every_java_class_it_replaces() {
    offers(
        (
            Java,
            "package p; import java.util.*; public interface S { \
             void a(java.lang.annotation.Annotation a, Map.Entry<String, Integer> e); \
             void b(Enum<?> e, ListIterator<String> i); }",
        ),
        Kotlin,
        "import p.S\nclass C : S {\n    override |\n}\n",
        &[
            "override fun a(a: Annotation, e: Map.Entry<String, Int?>)",
            "override fun b(e: Enum<*>, i: ListIterator<String>)",
        ],
    );
}

/// Kotlin refuses `Collection<in E>` and `Comparable<out E>`, whose
/// parameters have the opposite variance.
#[test]
fn a_java_wildcard_is_a_projection_kotlin_accepts() {
    let Some(found) = library_stubs(
        Kotlin,
        "class C : java.util.concurrent.BlockingQueue<String> {\n    override fun drain|\n}\n",
    ) else {
        return;
    };
    assert!(
        found.contains(&unimplemented(
            Kotlin,
            "override fun drainTo(c: MutableCollection<in String>): Int"
        )),
        "{found:#?}"
    );
    offers(
        (
            Java,
            "package p; public interface S<E> { void f(Comparable<? extends E> c); }",
        ),
        Kotlin,
        "import p.S\nclass C : S<String> {\n    override |\n}\n",
        &["override fun f(c: Comparable<*>)"],
    );
}

#[test]
fn kotlin_writes_a_raw_java_type_with_star_arguments() {
    offers(
        (
            Java,
            "package p; import java.util.*; public interface S { Class f(List l, Map m); }",
        ),
        Kotlin,
        "import p.S\nclass C : S {\n    override |\n}\n",
        &["override fun f(l: List<*>, m: Map<*, *>): Class<*>"],
    );
}

#[test]
fn a_kotlin_override_keeps_the_public_that_widens_it() {
    assert_eq!(
        stubs(
            &[(Kotlin, "abstract class S { protected abstract fun f() }")],
            Kotlin,
            "class C : S() {\n    public override |\n}\n",
        ),
        [unimplemented(Kotlin, "public override fun f()")]
    );
}

#[test]
fn kotlin_quotes_the_segments_of_a_java_package() {
    assert_eq!(
        stubs(
            &[
                (Java, "package p.in; public class Foo {}"),
                (Java, "package p; public interface S { p.in.Foo f(); }"),
            ],
            Kotlin,
            "import p.S\nclass C : S {\n    override |\n}\n",
        ),
        [unimplemented(Kotlin, "override fun f(): p.`in`.Foo")]
    );
}

/// `Any.equals` takes `Any?`, and kotlinc reads a Java override of it so.
#[test]
fn kotlin_overrides_a_java_equals_with_a_nullable_parameter() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package p; public class S { public boolean equals(Object o) { return true; } }");
    let text = "import p.S\nclass C : S() {\n    override \n}\n";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let offset = TextSize::of(&text[..text.find("override ").unwrap() + "override ".len()]);
    let found = completion(db.db(), file, offset);
    let signatures: Vec<&str> = found
        .items
        .iter()
        .filter(|item| item.label == "equals")
        .filter_map(|item| item.detail.as_deref())
        .collect();
    assert_eq!(signatures, ["override fun equals(o: Any?): Boolean"]);
}

#[test]
fn an_inferred_type_is_written_for_the_overriding_class() {
    let base = "package p\nclass Foo\nclass Box<T>(val t: T)\n\
                open class S<T>(val t: T) {\n    open fun f() = Foo()\n    open fun g() = t\n    \
                open fun h() = Box(t)\n}\n";
    let call = |name: &str, ty: &str| {
        format!("override fun {name}(): {ty} {{\n    return super.{name}()\n}}")
    };
    assert_eq!(
        stubs(
            &[(Kotlin, base)],
            Kotlin,
            "import p.S\nclass C : S<String>(\"\") {\n    override fun |\n}\n",
        ),
        [
            call("f", "p.Foo"),
            call("g", "String"),
            call("h", "p.Box<String>"),
        ]
    );
}

#[test]
fn a_type_argument_is_written_as_the_overriding_file_reads_it() {
    let base = "package p\nclass Foo\ninterface S<T> { fun f(t: T) }\n";
    offers(
        (Kotlin, base),
        Kotlin,
        "import p.S\nclass C : S<p.Foo> {\n    override |\n}\n",
        &["override fun f(t: p.Foo)"],
    );
    offers(
        (
            Java,
            "package p; public interface S<T> { void f(T t); class Foo {} }",
        ),
        Java,
        "class C implements p.S<p.S.Foo> {\n    |\n}\n",
        &["public void f(Foo t)"],
    );
}

#[test]
fn kotlin_qualifies_a_builtin_the_file_shadows() {
    offers(
        (Kotlin, "package p\ninterface S { fun f(l: List<Int>) }\n"),
        Kotlin,
        "package q\nimport p.S\nclass List\nclass C : S {\n    override |\n}\n",
        &["override fun f(l: kotlin.collections.List<Int>)"],
    );
}

#[test]
fn a_method_type_parameter_does_not_capture_a_type_argument() {
    offers(
        (Java, "interface S<E> { <T> T f(E e, T t); <T> T g(T t); }"),
        Java,
        "class C<T> implements S<java.util.List<T>> {\n    |\n}\n",
        &[
            "public <T2> T2 f(java.util.List<T> e, T2 t)",
            "public <T> T g(T t)",
        ],
    );
    offers(
        (Kotlin, "interface S<E> { fun <T : Any> f(e: E, t: T): T? }"),
        Kotlin,
        "class C<T> : S<List<T>> {\n    override |\n}\n",
        &["override fun <T2 : Any> f(e: List<T>, t: T2): T2?"],
    );
}

#[test]
fn java_renames_a_parameter_whose_name_it_reserves() {
    offers(
        (
            Kotlin,
            "interface S { fun f(default: Int, defaultValue: Int, `my name`: Int) }",
        ),
        Java,
        "class C implements S {\n    |\n}\n",
        &["public void f(int defaultValue2, int defaultValue, int value)"],
    );
}

#[test]
fn java_reads_a_kotlin_vararg_as_kotlinc_compiles_it() {
    offers(
        (
            Kotlin,
            "interface S {\n    fun f(vararg a: Int, b: Int)\n    fun g(vararg a: String)\n}",
        ),
        Java,
        "class C implements S {\n    |\n}\n",
        &[
            "public void f(int[] a, int b)",
            "public void g(String... a)",
        ],
    );
}

/// The members of a raw supertype have their erased signatures (JLS 4.8).
#[test]
fn an_override_of_a_raw_supertype_is_erased() {
    offers(
        (
            Java,
            "interface S<T extends CharSequence, U> { \
             <V extends T> java.util.List<V> f(T t, U[] u, java.util.List<? super T> l); }",
        ),
        Java,
        "class C implements S {\n    |\n}\n",
        &["public java.util.List f(CharSequence t, Object[] u, java.util.List l)"],
    );
}

/// The Java stubs over a compiled Kotlin class take the JVM's parameters,
/// the Kotlin ones the declaration's.
#[test]
fn a_compiled_kotlin_member_reads_as_the_overriding_language_does() {
    let kotlin =
        "class C : kotlin.coroutines.ContinuationInterceptor {\n    override fun inter|\n}\n";
    let java = "class C implements kotlin.coroutines.ContinuationInterceptor {\n    inter|\n}\n";
    let (Some(kotlin), Some(java)) = (library_stubs(Kotlin, kotlin), library_stubs(Java, java))
    else {
        return;
    };
    let kotlin_signature = "override fun <T> interceptContinuation(continuation: \
         kotlin.coroutines.Continuation<T>): kotlin.coroutines.Continuation<T>";
    assert!(
        kotlin.contains(&unimplemented(Kotlin, kotlin_signature)),
        "{kotlin:#?}"
    );
    let java_signature = "public <T> kotlin.coroutines.Continuation<T> interceptContinuation(\
         kotlin.coroutines.Continuation<? super T> continuation)";
    assert!(
        java.contains(&unimplemented(Java, java_signature)),
        "{java:#?}"
    );
}

const NULLNESS_ANNOTATIONS: [(Language, &str); 6] = [
    (
        Java,
        "package org.jetbrains.annotations; public @interface Nullable {}",
    ),
    (
        Java,
        "package org.jetbrains.annotations; public @interface NotNull {}",
    ),
    (
        Java,
        "package org.jspecify.annotations; public @interface Nullable {}",
    ),
    (
        Java,
        "package org.jspecify.annotations; public @interface NonNull {}",
    ),
    (
        Java,
        "package org.jspecify.annotations; public @interface NullMarked {}",
    ),
    (
        Java,
        "package org.jspecify.annotations; public @interface NullUnmarked {}",
    ),
];

/// A Java interface with a nullness annotation on some of its types.
const ANNOTATED: &str = "package p;
import org.jetbrains.annotations.*;
public interface S {
    @Nullable String a(@Nullable String string);
    @NotNull String b(@NotNull String string);
    String c(String string);
    @Nullable Integer d(@NotNull Integer integer);
    Integer e(Integer integer);
    <T> T f(T t);
}
";

/// A Java interface whose types are non-null where nothing says otherwise.
const NULL_MARKED: &str = "package p;
import java.util.*;
import org.jspecify.annotations.*;
@NullMarked public interface M {
    Integer a(Integer integer);
    @Nullable Integer b(Map<String, Integer> map);
    <T> T c(T t);
    @NullUnmarked interface U { Integer a(Integer integer); <T> T c(T t); }
    @NullUnmarked Integer e(Integer integer);
}
";

/// [`ANNOTATED`] and [`NULL_MARKED`] as javac compiles them with `-g:none`,
/// by class file.
const NULLNESS_CLASSES: [(&str, &str); 3] = [
    (
        "p/S.class",
        "cafebabe000000470015070002010003702f530700040100106a6176612f6c616e672f4f626a656374010001\
         61010026284c6a6176612f6c616e672f537472696e673b294c6a6176612f6c616e672f537472696e673b0100\
         1b52756e74696d65496e76697369626c65416e6e6f746174696f6e730100244c6f72672f6a6574627261696e\
         732f616e6e6f746174696f6e732f4e756c6c61626c653b01001f52756e74696d65496e76697369626c655479\
         7065416e6e6f746174696f6e7301002452756e74696d65496e76697369626c65506172616d65746572416e6e\
         6f746174696f6e73010001620100234c6f72672f6a6574627261696e732f616e6e6f746174696f6e732f4e6f\
         744e756c6c3b0100016301000164010028284c6a6176612f6c616e672f496e74656765723b294c6a6176612f\
         6c616e672f496e74656765723b0100016501000166010026284c6a6176612f6c616e672f4f626a6563743b29\
         4c6a6176612f6c616e672f4f626a6563743b0100095369676e617475726501001e3c543a4c6a6176612f6c61\
         6e672f4f626a6563743b3e2854543b2954543b06010001000300000000000604010005000600030007000000\
         0600010008000000090000000f000214000008000016000000080000000a0000000701000100080000040100\
         0b000600030007000000060001000c000000090000000f00021400000c0000160000000c0000000a00000007\
         010001000c00000401000d000600000401000e000f000300070000000600010008000000090000000f000214\
         0000080000160000000c0000000a00000007010001000c000004010010000f00000401001100120001001300\
         00000200140000",
    ),
    (
        "p/M.class",
        "cafebabe000000470019070002010003702f4d0700040100106a6176612f6c616e672f4f626a656374010001\
         61010028284c6a6176612f6c616e672f496e74656765723b294c6a6176612f6c616e672f496e74656765723b\
         01000162010024284c6a6176612f7574696c2f4d61703b294c6a6176612f6c616e672f496e74656765723b01\
         00095369676e617475726501004b284c6a6176612f7574696c2f4d61703c4c6a6176612f6c616e672f537472\
         696e673b4c6a6176612f6c616e672f496e74656765723b3e3b294c6a6176612f6c616e672f496e7465676572\
         3b01001d52756e74696d6556697369626c6554797065416e6e6f746174696f6e730100234c6f72672f6a7370\
         65636966792f616e6e6f746174696f6e732f4e756c6c61626c653b01000163010026284c6a6176612f6c616e\
         672f4f626a6563743b294c6a6176612f6c616e672f4f626a6563743b01001e3c543a4c6a6176612f6c616e67\
         2f4f626a6563743b3e2854543b2954543b0100016501001952756e74696d6556697369626c65416e6e6f7461\
         74696f6e730100274c6f72672f6a737065636966792f616e6e6f746174696f6e732f4e756c6c556e6d61726b\
         65643b0100254c6f72672f6a737065636966792f616e6e6f746174696f6e732f4e756c6c4d61726b65643b01\
         000b4e6573744d656d62657273070016010005702f4d245501000c496e6e6572436c61737365730100015506\
         010001000300000000000404010005000600000401000700080002000900000002000a000b00000008000114\
         00000c00000401000d000e0001000900000002000f0401001000060001001100000006000100120000000300\
         11000000060001001300000014000000040001001500170000000a00010015000100180609",
    ),
    (
        "p/M$U.class",
        "cafebabe000000470012070002010005702f4d24550700040100106a6176612f6c616e672f4f626a65637401\
         000161010028284c6a6176612f6c616e672f496e74656765723b294c6a6176612f6c616e672f496e74656765\
         723b01000163010026284c6a6176612f6c616e672f4f626a6563743b294c6a6176612f6c616e672f4f626a65\
         63743b0100095369676e617475726501001e3c543a4c6a6176612f6c616e672f4f626a6563743b3e2854543b\
         2954543b01001952756e74696d6556697369626c65416e6e6f746174696f6e730100274c6f72672f6a737065\
         636966792f616e6e6f746174696f6e732f4e756c6c556e6d61726b65643b0100084e657374486f737407000f\
         010003702f4d01000c496e6e6572436c61737365730100015506010001000300000000000204010005000600\
         000401000700080001000900000002000a0003000b000000060001000c0000000d00000002000e0010000000\
         0a00010001000e00110609",
    ),
];

/// The stubs a Kotlin class extending `base` is offered, which `source`
/// declares or, without one, the class files of [`NULLNESS_CLASSES`] do.
/// `None` for the class files where the machine lacks a JDK.
fn nullness_stubs(source: Option<&str>, base: &str) -> Option<Vec<String>> {
    use std::io::Write as _;

    let text = format!("import p.*\nclass C : {base} {{\n    override |\n}}\n");
    if let Some(source) = source {
        let mut others = NULLNESS_ANNOTATIONS.to_vec();
        others.push((Java, source));
        return Some(stubs(&others, Kotlin, &text));
    }
    let image = vlie_binary_archives::detect_jdk().path()?.to_path_buf();
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("nullness.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    for (path, hex) in NULLNESS_CLASSES {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    let mut db = TestDb::new();
    let jars = vec![
        vlie_salsa::JarEntry::new(image, [0x63; 16]),
        vlie_salsa::JarEntry::new(jar, [0x64; 16]),
    ];
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    Some(stubs_in(db, Kotlin, &text))
}

#[track_caller]
fn kotlin_reads_nullness(source: &str, base: &str, expected: &[&str]) {
    let expected: Vec<String> = expected
        .iter()
        .map(|signature| unimplemented(Kotlin, signature))
        .collect();
    assert_eq!(nullness_stubs(Some(source), base), Some(expected.clone()));
    if let Some(compiled) = nullness_stubs(None, base) {
        assert_eq!(compiled, expected, "from class files");
    }
}

/// An unannotated type is written non-null, but for the wrapper class of a
/// primitive, whose value Kotlin takes as nullable.
#[test]
fn kotlin_keeps_the_nullness_a_java_annotation_states() {
    kotlin_reads_nullness(
        ANNOTATED,
        "S",
        &[
            "override fun <T> f(t: T): T",
            "override fun a(string: String?): String?",
            "override fun b(string: String): String",
            "override fun c(string: String): String",
            "override fun d(integer: Int): Int?",
            "override fun e(integer: Int?): Int?",
        ],
    );
}

/// kotlinc refuses a nullable type, and a type parameter that admits null,
/// where a `@NullMarked` scope makes the overridden one non-null.
#[test]
fn kotlin_reads_the_types_of_a_null_marked_scope_as_non_null() {
    kotlin_reads_nullness(
        NULL_MARKED,
        "M",
        &[
            "override fun <T : Any> c(t: T): T",
            "override fun a(integer: Int): Int",
            "override fun b(map: Map<String, Int>): Int?",
            "override fun e(integer: Int): Int",
        ],
    );
    kotlin_reads_nullness(
        NULL_MARKED,
        "M.U",
        &[
            "override fun <T> c(t: T): T",
            "override fun a(integer: Int?): Int?",
        ],
    );
    let nested = "package p;
        import java.util.*;
        import org.jspecify.annotations.*;
        @NullMarked public interface N {
            List<Integer> a(List<@Nullable Integer> list);
            <T extends @Nullable Object> @Nullable T b(T t);
            <T extends Object> T c(T t);
        }";
    let signatures = [
        "override fun <T : Any> c(t: T): T",
        "override fun <T> b(t: T): T?",
        "override fun a(list: List<Int?>): List<Int>",
    ];
    assert_eq!(
        nullness_stubs(Some(nested), "N").unwrap(),
        signatures.map(|signature| unimplemented(Kotlin, signature))
    );
}

/// The stubs offered at `|` in the Java class `text` over the Kotlin file
/// `base`, compiled with the arguments `arguments`.
fn java_stubs_over(base: &str, arguments: &[&str], text: &str) -> Vec<String> {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let mut db = TestDb::new();
    for source in JDK {
        db.add_java(source);
    }
    let (_, base) = db.add_kotlin(base);
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let (file, id) = db.add_java(&text.replace('|', ""));
    db.seal_workspace();
    let main = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let arguments: Vec<String> = arguments.iter().map(|&a| a.to_owned()).collect();
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&arguments))),
        ..Default::default()
    };
    let table = FileCompilations::builder(
        BTreeMap::from([(base, main.clone()), (id, main.clone())]),
        BTreeMap::from([(main, compilation)]),
    )
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let mut found: Vec<String> = completion(db.db(), file, offset)
        .items
        .iter()
        .filter_map(|item| Some(item.stub.as_ref()?.text("    ")))
        .collect();
    found.sort_unstable();
    found
}

/// Java overrides the method kotlinc compiles, whose name takes the module of
/// an `internal` member and the hash of a value class, which Java can't write.
#[test]
fn java_overrides_a_kotlin_member_by_its_jvm_name() {
    let base = "@JvmInline value class V(val x: Int)\n\
                open class S {\n    internal open fun f() {}\n    open fun g() {}\n    \
                @PublishedApi internal open fun h() {}\n    \
                internal open val p: Int = 1\n    open fun v(v: V) {}\n    \
                internal open fun w(v: V) {}\n}\n";
    let overriding =
        |name: &str| format!("@Override\npublic void {name}() {{\n    super.{name}();\n}}");
    let text = "class C extends S {\n    |\n}\n";
    assert_eq!(
        java_stubs_over(base, &["-module-name=my-app"], text),
        [
            "@Override\npublic int getP$my_app() {\n    return super.getP$my_app();\n}".to_owned(),
            overriding("f$my_app"),
            overriding("g"),
            overriding("h"),
        ]
    );
}
