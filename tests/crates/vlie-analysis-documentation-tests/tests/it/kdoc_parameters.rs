// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which overload a KDoc link with parameter types names. Each overload
//! gives its parameters names of its own, which tell it in the answers.

use std::sync::Arc;

use vlie_analysis_documentation::documentation::{DocTarget, references, resolve_reference};
use vlie_core::Language;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::DefKind;
use vlie_salsa::{ClasspathInput, SourceFile, TestDb};
use vlie_test_mocks::MemoryArchiveSource;

use crate::support::comment_with;

/// The types of the standard library that the links write.
const KOTLIN: [&str; 2] = [
    "package kotlin
open class Any
class Int
class Long
class Boolean
class String
class Array<T>
class IntArray
annotation class JvmName(val name: String)",
    "package kotlin.collections
interface List<out E>
interface Set<out E>",
];

/// The member `target` is and the names of its parameters without the
/// receiver, as `f(a,b)`, or the types of those of a library, whose class
/// files hold no names.
fn describe(db: &TestDb, file: SourceFile, target: Option<&DocTarget<'_>>) -> String {
    let (owner, index) = match target {
        None => return "nothing".to_owned(),
        Some(DocTarget::Symbol(DefKind::Function(id))) => (id.owner, id.index),
        Some(DocTarget::Symbol(DefKind::Constructor(id))) => (id.owner, id.index),
        Some(_) => return "no function".to_owned(),
    };
    let db = db.db();
    let decl = type_decl_in(db, ClassViewKey::of_file(db, file.file_id(db)), owner);
    let member = decl.member(db, index).expect("the member exists");
    let (MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params }) =
        &member.kind
    else {
        panic!("a function or a constructor")
    };
    let params: Vec<String> = if member.source_location.is_some() {
        let names = params.iter().map(|p| p.name.to_string());
        names.filter(|name| !name.starts_with("$this$")).collect()
    } else {
        let types = decl
            .kotlin_value_parameters(index)
            .expect("a Kotlin member");
        types.iter().map(type_name).collect()
    };
    format!("{}({})", member.name, params.join(","))
}

fn type_name(ty: &vlie_item_tree::TypeRef) -> String {
    use vlie_item_tree::TypeRef;
    match ty {
        TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. } => name.to_string(),
        TypeRef::Array { element, .. } => format!("{}[]", type_name(element)),
        _ => "another type".to_owned(),
    }
}

#[track_caller]
fn assert_links(db: &TestDb, file: SourceFile, expected: &[(&str, &str)]) {
    let comment = comment_with(db, file, "marker");
    let text = file.content(db.db());
    let found: Vec<(&str, String)> = references(&comment, Language::Kotlin)
        .into_iter()
        .map(|range| {
            let link = &text[range];
            (
                link,
                describe(
                    db,
                    file,
                    resolve_reference(db.db(), file, &comment, link).as_ref(),
                ),
            )
        })
        .collect();
    let found: Vec<(&str, &str)> = found.iter().map(|(l, t)| (*l, t.as_str())).collect();
    assert_eq!(found, expected, "in {text}");
}

/// Checks the links of a comment written at the `$` of `source`: each name
/// the member `expected` lists for it.
#[track_caller]
fn assert_taken(source: &str, expected: &[(&str, &str)]) {
    assert_taken_beside(&[], source, expected);
}

/// [`assert_taken`] with the other Kotlin files `beside`.
#[track_caller]
fn assert_taken_beside(beside: &[&str], source: &str, expected: &[(&str, &str)]) {
    let mut db = TestDb::new();
    let file = db.add_kotlin(&with_links(source, expected)).0;
    for other in KOTLIN.iter().chain(beside) {
        db.add_kotlin(other);
    }
    db.seal_workspace();
    assert_links(&db, file, expected);
}

fn with_links(source: &str, expected: &[(&str, &str)]) -> String {
    let links: Vec<String> = expected
        .iter()
        .map(|(link, _)| format!("[{link}]"))
        .collect();
    source.replacen('$', &format!("/** marker {} */", links.join(" ")), 1)
}

#[test]
fn the_written_types_tell_the_overloads_of_a_member_apart() {
    assert_taken(
        "package p
class A {
    $
    fun f() {}
    fun f(number: Int) {}
    fun f(text: String) {}
    fun f(text: String, number: Int) {}
    fun f(list: List<String>) {}
}",
        &[
            ("f", "f()"),
            ("f()", "f()"),
            ("f( )", "f()"),
            ("f(Int)", "f(number)"),
            ("f(String)", "f(text)"),
            ("f(kotlin.String)", "f(text)"),
            ("f(String, Int)", "f(text,number)"),
            ("f(Int, String)", "nothing"),
            ("f(List<String>)", "f(list)"),
            ("f(List)", "f(list)"),
            ("f(Set<String>)", "nothing"),
            ("f(Boolean)", "nothing"),
            ("A.f(Int)", "f(number)"),
            ("p.A.f(Int)", "f(number)"),
            ("A#f(Int)", "f(number)"),
        ],
    );
}

#[test]
fn the_written_types_tell_top_level_overloads_apart() {
    assert_taken_beside(
        &[
            "package p\nfun g(long: Long) {}\nfun only(number: Int) {}",
            "package q\nfun h(text: String) {}\nfun h(number: Int) {}",
            "package r\nfun only(text: String) {}",
        ],
        "package p
import q.h
import r.*
fun g(number: Int) {}
fun g(text: String) {}
$
class K",
        &[
            ("g(Int)", "g(number)"),
            ("g(String)", "g(text)"),
            ("p.g(String)", "g(text)"),
            ("g()", "nothing"),
            ("g(Long)", "g(long)"),
            ("h(Int)", "h(number)"),
            ("h(String)", "h(text)"),
            // The package's own declaration hides no other one that takes
            // what the link writes.
            ("only(Int)", "only(number)"),
            ("only(String)", "only(text)"),
        ],
    );
}

/// Kotlin imports some packages into each file, after those the file imports.
#[test]
fn a_function_of_a_default_import_is_read_last() {
    assert_taken_beside(
        &[
            "package kotlin.io\nfun println() {}\nfun println(message: Any) {}",
            "package kotlin.text\nfun own(text: Int) {}\nfun starred(text: Int) {}",
            "package kotlin.time\nfun timed() {}",
            "package q\nfun starred(star: Int) {}",
        ],
        "package p
import q.*
fun own(own: Int) {}
$
class K",
        &[
            ("println", "println()"),
            ("println(Any)", "println(message)"),
            ("own(Int)", "own(own)"),
            ("starred(Int)", "starred(star)"),
            // `kotlin.time` is no default import.
            ("timed", "nothing"),
            ("kotlin.time.timed", "timed()"),
        ],
    );
}

/// `Int` and `Int?` are types of their own, and each stands for the other
/// where it is the only one. So do two lists of other elements.
#[test]
fn the_same_type_is_taken_before_one_of_the_same_erasure() {
    assert_taken(
        "package p
class A {
    $
    fun both(maybe: Int?) {}
    fun both(sure: Int) {}
    fun maybe(maybe: Int?) {}
    fun sure(sure: String) {}
    @JvmName(\"numbers\") fun lists(numbers: List<Int>) {}
    @JvmName(\"texts\") fun lists(texts: List<String>) {}
}",
        &[
            ("both(Int)", "both(sure)"),
            ("both(Int?)", "both(maybe)"),
            ("maybe(Int)", "maybe(maybe)"),
            ("maybe(Long)", "nothing"),
            ("sure(String?)", "sure(sure)"),
            ("lists(List<String>)", "lists(texts)"),
            ("lists(List<Int>)", "lists(numbers)"),
            ("lists(List<Long>)", "lists(numbers)"),
            ("lists(List)", "lists(numbers)"),
        ],
    );
}

#[test]
fn a_constructor_is_taken_by_its_parameters() {
    assert_taken(
        "package p
open class Base(base: Long)
class C(number: Int) : Base(1) {
    constructor(text: String) : this(1)
    $
    fun f() {}
}",
        &[
            ("C(Int)", "<init>(number)"),
            ("C(String)", "<init>(text)"),
            ("C.C(String)", "<init>(text)"),
            ("p.Base.Base(Long)", "<init>(base)"),
            // Nobody inherits a constructor.
            ("C(Long)", "nothing"),
            ("C.Base(Long)", "nothing"),
        ],
    );
}

#[test]
fn an_overload_of_a_supertype_or_an_outer_class_is_taken_when_no_nearer_one_fits() {
    assert_taken(
        "package p
open class Base {
    fun f(base: Int, second: Int) {}
    open fun f(base: Int) {}
}
class Outer {
    fun f(outer: String) {}
    class A : Base() {
        $
        override fun f(own: Int) {}
        fun f() {}
    }
}",
        &[
            ("f", "f(own)"),
            ("f(Int)", "f(own)"),
            ("f(Int, Int)", "f(base,second)"),
            ("f(String)", "f(outer)"),
            ("A.f(Int, Int)", "f(base,second)"),
            ("Outer.A.f(Int, Int)", "f(base,second)"),
            ("Outer.A.f(String)", "nothing"),
        ],
    );
}

#[test]
fn a_type_variable_is_taken_by_its_name_and_as_the_type_it_stands_for() {
    assert_taken(
        "package p
class Named
open class Box<T> {
    fun put(variable: T) {}
    fun put(any: Any) {}
    fun <E> each(element: E) {}
    fun lists(list: List<T>) {}
}
fun <T, Named> top(variable: T, other: Named) {}
class Texts : Box<String>() {
    $
    fun f() {}
}",
        &[
            ("put(String)", "put(variable)"),
            ("put(Any)", "put(any)"),
            ("put(Int)", "nothing"),
            ("Box.put(T)", "put(variable)"),
            ("each(E)", "each(element)"),
            // The erasure of `E` is `Any`, and `E` is still no `Any`.
            ("each(Any)", "nothing"),
            ("lists(List<String>)", "lists(list)"),
            ("top(T, Named)", "top(variable,other)"),
            ("top(Named, T)", "nothing"),
        ],
    );
}

#[test]
fn a_vararg_takes_its_element_and_its_array() {
    assert_taken(
        "package p
class A {
    $
    fun one(vararg texts: String) {}
    fun one(text: String) {}
    fun numbers(vararg numbers: Int) {}
    fun numbers(vararg numbers: Int, text: String) {}
    fun <T> all(vararg all: T) {}
    fun array(array: IntArray) {}
    fun rows(vararg rows: IntArray) {}
}",
        &[
            ("one(String)", "one(text)"),
            ("one(Array<String>)", "one(texts)"),
            ("one(String, String)", "nothing"),
            ("numbers(Int)", "numbers(numbers)"),
            ("numbers(IntArray)", "numbers(numbers)"),
            ("numbers(Array<Int>)", "nothing"),
            ("numbers(Int, String)", "numbers(numbers,text)"),
            ("all(T)", "all(all)"),
            ("all(Array<T>)", "all(all)"),
            ("all(E)", "nothing"),
            ("array(Int)", "nothing"),
            ("array(IntArray)", "array(array)"),
            ("rows(IntArray)", "rows(rows)"),
            ("rows(Array<IntArray>)", "rows(rows)"),
            ("rows(Int)", "nothing"),
        ],
    );
}

#[test]
fn a_receiver_is_no_parameter_of_an_extension() {
    assert_taken(
        "package p
fun String.top(number: Int) {}
class A {
    $
    fun String.member(number: Int) {}
}",
        &[
            ("member(Int)", "member(number)"),
            ("member(String, Int)", "nothing"),
            ("member(String)", "nothing"),
            ("top(Int)", "top(number)"),
            ("top(String, Int)", "nothing"),
        ],
    );
}

#[test]
fn a_type_that_does_not_resolve_is_taken_by_its_simple_name() {
    assert_taken(
        "package p
class Other
class O {
    class In
    fun inner(inner: In) {}
    fun inner(text: String) {}
}
fun gone(gone: Gone) {}
fun gone(lost: some.Lost) {}
fun gone(list: List<Gone>) {}
fun many(vararg many: Gone) {}
$
fun f() {}",
        &[
            ("gone(Gone)", "gone(gone)"),
            ("gone(Lost)", "gone(lost)"),
            ("gone(some.Lost)", "gone(lost)"),
            ("gone(Missing)", "nothing"),
            ("gone(Other)", "nothing"),
            ("gone(List<Gone>)", "gone(list)"),
            ("many(Gone)", "many(many)"),
            ("many(Array<Gone>)", "many(many)"),
            ("many(Array<Missing>)", "nothing"),
            ("O.inner(O.In)", "inner(inner)"),
            // `In` is no name here, as it is where `O` declares it.
            ("O.inner(In)", "inner(inner)"),
        ],
    );
}

/// Two classes of one simple name are still two classes.
#[test]
fn a_type_that_resolves_is_not_taken_by_its_simple_name() {
    assert_taken_beside(
        &["package q\nclass Date"],
        "package p
class Date
fun f(own: Date) {}
fun f(other: q.Date) {}
fun g(own: Date) {}
$
class K",
        &[
            ("f(Date)", "f(own)"),
            ("f(q.Date)", "f(other)"),
            ("g(q.Date)", "nothing"),
        ],
    );
}

#[test]
fn a_type_alias_stands_for_its_type() {
    assert_taken(
        "package p
typealias Text = String
fun f(text: Text) {}
fun f(number: Int) {}
$
class K",
        &[("f(Text)", "f(text)"), ("f(String)", "f(text)")],
    );
}

#[test]
fn a_property_takes_no_parameter_list() {
    assert_taken(
        "package p
val size = 1
val name = \"\"
fun name() {}
class A {
    val item = 1
    $
    fun item() {}
    val alone = 1
}",
        &[
            ("item", "no function"),
            ("item()", "item()"),
            ("alone", "no function"),
            ("alone()", "nothing"),
            ("size()", "nothing"),
            ("name()", "name()"),
        ],
    );
}

#[test]
fn a_list_that_holds_no_types_names_nothing() {
    assert_taken(
        "package p
$
fun f(a: Int) {}
fun f(a: Int, b: Int) {}",
        &[
            ("f(Int)", "f(a)"),
            ("f(Int,)", "nothing"),
            ("f(,)", "nothing"),
            ("f(a: Int)", "nothing"),
            ("f(Int Int)", "nothing"),
            ("f(@A Int)", "nothing"),
            ("f(List<Int)", "nothing"),
            ("f(1)", "nothing"),
        ],
    );
}

/// A comma between type arguments separates no parameters.
#[test]
fn type_arguments_are_part_of_their_parameter() {
    assert_taken(
        "package p
$
fun f(map: Map<String, List<Int>>, text: String) {}
fun f(map: Map<String, Int>) {}",
        &[
            ("f(Map<String, List<Int>>, String)", "f(map,text)"),
            ("f(Map<String, Int>)", "f(map)"),
            ("f(Map<String, Int>, Map<String, Int>)", "nothing"),
        ],
    );
}

/// A Java method is read as Kotlin reads it: `int` and `Integer` are `Int`.
/// The overload a link names changes with the parameters of another file's
/// functions, with the type a name stands for and with the types written.
#[test]
fn a_link_follows_the_edits_of_what_it_is_compared_with() {
    let library = "package q\nclass Left\nclass Right\n\
                   fun f(left: Left) {}\nfun f(right: Right) {}";
    let mut db = TestDb::new();
    let (library_file, _) = db.add_kotlin(library);
    let source = "package p\nimport q.*\n/** marker [f(Left)] [f(Right)] */\nclass K";
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    assert_links(
        &db,
        file,
        &[("f(Left)", "f(left)"), ("f(Right)", "f(right)")],
    );
    let swapped = library.replace("right: Right", "both: Left, right: Right");
    db.set_file_text(library_file, &swapped);
    assert_links(
        &db,
        file,
        &[("f(Left)", "f(left)"), ("f(Right)", "nothing")],
    );
    db.set_file_text(library_file, library);
    let renamed = source
        .replace("import q.*", "import q.*\nimport q.Right as Left")
        .replace(" [f(Right)]", "");
    db.set_file_text(file, &renamed);
    assert_links(&db, file, &[("f(Left)", "f(right)")]);
}

/// `IntArray` is `int[]` on the JVM and `Array<Int>` is `Integer[]`, so the
/// two never stand for each other. The variance of an array's element does
/// not tell two arrays apart.
#[test]
fn an_array_is_taken_by_what_it_holds() {
    assert_taken(
        "package p
class A {
    $
    fun f(boxes: Array<Int>) {}
    fun f(ints: IntArray) {}
    fun f(texts: Array<String>) {}
    fun f(rows: Array<Array<String>>) {}
    fun one(only: Array<out String>) {}
    fun grid(grid: Array<IntArray>) {}
    fun some(vararg some: Int?) {}
}",
        &[
            ("f(Array<Int>)", "f(boxes)"),
            ("f(IntArray)", "f(ints)"),
            ("f(Array<String>)", "f(texts)"),
            ("f(Array<Array<String>>)", "f(rows)"),
            ("f(Array<Long>)", "nothing"),
            ("f(Array<Array<Int>>)", "nothing"),
            ("f(Array<out String>)", "f(texts)"),
            ("one(Array<String>)", "one(only)"),
            ("one(Array<Int>)", "nothing"),
            ("grid(Array<IntArray>)", "grid(grid)"),
            ("grid(Array<Array<Int>>)", "nothing"),
            ("some(Int?)", "some(some)"),
            ("some(Array<Int?>)", "some(some)"),
            ("some(IntArray)", "nothing"),
        ],
    );
}

#[test]
fn a_java_method_takes_the_kotlin_types_it_is_read_with() {
    let source = "package p\nimport j.J\n$\nclass K";
    let expected = [
        ("J.take(Int)", "take(number)"),
        ("J.take(String)", "take(text)"),
        ("J.take(Array<String>)", "take(texts)"),
        ("J.boxed(Int)", "boxed(number)"),
        ("J.boxed(Long)", "nothing"),
        ("J.take(java.util.List<String>)", "nothing"),
        ("J.J(Int)", "<init>(number)"),
    ];
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class Integer {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java(
        "package j; public class J { public J(int number) {}
public void take(int number) {} public void take(String text) {}
public void take(String[] texts) {} public void boxed(Integer number) {} }",
    );
    let file = db.add_kotlin(&with_links(source, &expected)).0;
    db.seal_workspace();
    assert_links(&db, file, &expected);
}

/// The members of a class file and the top-level functions of a library's
/// facades, which hold another class's name in their class files.
#[test]
fn a_library_overload_is_taken_as_a_source_one_is() {
    let source = "package p
import lib.flow.pick
import lib.flow.Left
import lib.calls.*
import lib.overloads.VisibleOverloads
import lib.overloads.Client
$
class K";
    let expected = [
        ("pick(Left)", "pick(Left)"),
        ("pick(lib.flow.Right)", "pick(Right)"),
        ("pick(lib.flow.Both)", "nothing"),
        ("lib.flow.pick(lib.flow.Right)", "pick(Right)"),
        ("lib.flow.flowOf(T)", "flowOf(T[])"),
        ("launch(Int)", "launch(Int)"),
        ("launch()", "nothing"),
        // The receiver is the first parameter of the class file's method.
        ("partTwo()", "partTwo()"),
        ("partTwo(Int)", "nothing"),
        ("VisibleOverloads.pick(Client)", "pick(Client)"),
        ("VisibleOverloads.pick(Factory)", "pick(Factory)"),
        (
            "VisibleOverloads.pick(lib.overloads.Call.Factory)",
            "pick(Factory)",
        ),
    ];
    let mut archives = MemoryArchiveSource::new();
    let jars = [
        archives.zip(
            "mock/kotlin-multifile-overloads.jar",
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-overloads.jar"
            ))
            .as_slice(),
        ),
        archives.zip(
            "mock/kotlin-callables.jar",
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar"
            ))
            .as_slice(),
        ),
        archives.zip(
            "mock/kotlin-java-overloads.jar",
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../vlie-binary-library-tests/tests/fixtures/kotlin-java-overloads.jar"
            ))
            .as_slice(),
        ),
    ];
    let mut db = TestDb::new();
    archives.install(db.db_mut());
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    let file = db.add_kotlin(&with_links(source, &expected)).0;
    db.seal_workspace();
    assert_links(&db, file, &expected);
}
