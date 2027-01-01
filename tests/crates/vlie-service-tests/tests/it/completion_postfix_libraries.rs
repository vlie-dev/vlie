// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::ClasspathInput;
use vlie_salsa::JarEntry;
use vlie_salsa::TestDb;

use super::completion_public::end_of;
use vlie_ide_completion::completion::{CompletionKind, completion};

/// Whether `for` is among the postfix templates after each of `values`, an
/// expression of the function that `head` starts. Checks nothing on a machine
/// without a JDK and the Kotlin standard library, which fails under `CI`.
fn check(java: &str, head: &str, values: &[(&str, bool)]) {
    let image = vlie_binary_archives::detect_jdk()
        .path()
        .map(std::path::Path::to_path_buf);
    let library = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_fixtures::testing::lacks("a JDK", image.is_some())
        || vlie_fixtures::testing::lacks("the Kotlin standard library", library.is_some())
    {
        return;
    }
    let jars: Arc<[JarEntry]> = [image, library]
        .into_iter()
        .flatten()
        .zip([0x61u8, 0x62])
        .map(|(path, hash)| JarEntry::new(path, [hash; 16]))
        .collect();
    let texts: Vec<String> = values
        .iter()
        .map(|(value, _)| format!("{head}\n    {value}.\n}}\n"))
        .collect();
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.add_file_at("src/J.java", java, Java);
    let (file, _) = db.add_file_at("src/A.kt", "", Kotlin);
    db.seal_workspace();
    for (text, (value, expected)) in texts.iter().zip(values) {
        db.set_file_text(file, text);
        let found = completion(db.db(), file, end_of(text, &format!("    {value}.")));
        let templates: Vec<&str> = found
            .items
            .iter()
            .filter(|item| item.kind == CompletionKind::Snippet)
            .map(|item| item.label.as_str())
            .collect();
        assert!(templates.contains(&"let"), "{value}: {templates:?}");
        assert_eq!(
            templates.contains(&"for"),
            *expected,
            "{value}: {templates:?}"
        );
    }
}

/// REQ-9340: `for` is offered for a value of a type with operator members or
/// extensions for the loop, inherited ones too, and for the standard types as
/// the Kotlin library declares them.
#[test]
fn for_is_offered_for_the_types_of_the_library() {
    let head = "class Bag : Iterable<String> { override fun iterator(): Iterator<String> = TODO() }
open class Own { operator fun iterator(): Iterator<Int> = TODO() }
class Child : Own()
interface Named { val name: String }
fun <T : Iterable<Int>, B> f(
    bag: Bag, own: Own, child: Child, pairs: Map<String, Int>, cursor: Iterator<Int>,
    text: String, array: Array<String>, ints: IntArray, bounded: T, raw: B, one: Int,
    maybe: List<Int>?, any: Any, lost: List<Missing>, lostOrNull: List<Missing>?,
) {
    if (any !is List<*>) return";
    check(
        "",
        head,
        &[
            ("bag", true),
            ("own", true),
            ("child", true),
            ("pairs", true),
            ("cursor", true),
            ("text", true),
            ("array", true),
            ("ints", true),
            ("bounded", true),
            ("(1..2)", true),
            ("any", true),
            ("raw", false),
            ("one", false),
            ("maybe", false),
            ("maybe!!", true),
            ("lost", true),
            ("lostOrNull", false),
        ],
    );
}

/// REQ-9340: a function for the loop has to be an operator that takes no
/// argument, and what `iterator()` gives needs `hasNext()` with a `Boolean`
/// and `next()`.
#[test]
fn for_needs_every_function_of_the_loop() {
    let head = "class Plain { fun iterator(): Iterator<Int> = TODO() }
class Taking { operator fun iterator(step: Int): Iterator<Int> = TODO() }
class Number { operator fun iterator(): Int = 1 }
class Maybe { operator fun iterator(): Iterator<Int>? = null }
class NoFlag { operator fun hasNext(): Int = 1\n operator fun next() = 1 }
class NullFlag { operator fun hasNext(): Boolean? = true\n operator fun next() = 1 }
class NoOperator { operator fun hasNext() = true\n fun next() = 1 }
class Steps { operator fun hasNext() = true\n operator fun next() = 1 }
class OfNoFlag { operator fun iterator() = NoFlag() }
class OfNullFlag { operator fun iterator() = NullFlag() }
class OfNoOperator { operator fun iterator() = NoOperator() }
class OfSteps { operator fun iterator() = Steps() }
fun f(
    plain: Plain, taking: Taking, number: Number, maybe: Maybe, noFlag: OfNoFlag,
    nullFlag: OfNullFlag, noOperator: OfNoOperator, steps: OfSteps,
) {";
    check(
        "",
        head,
        &[
            ("plain", false),
            ("taking", false),
            ("number", false),
            ("maybe", false),
            ("noFlag", false),
            ("nullFlag", false),
            ("noOperator", false),
            ("steps", true),
        ],
    );
}

/// REQ-9340: extensions answer the loop where they are operators in scope and
/// take the value, and a plain member hides none of them.
#[test]
fn for_reads_operator_extensions_in_scope() {
    let head = "class Bare
class Unmarked
class Shadowed { fun iterator(): Int = 1 }
class Steps
class Nullable
operator fun Bare.iterator(): Steps = Steps()
fun Unmarked.iterator(): Steps = Steps()
operator fun Shadowed.iterator(): Steps = Steps()
operator fun Nullable.iterator(): Steps? = null
operator fun Steps?.hasNext(): Boolean = true
operator fun Steps?.next(): Int = 1
class Elsewhere { operator fun Plain.iterator(): Steps = Steps() }
class Plain
fun f(bare: Bare, unmarked: Unmarked, shadowed: Shadowed, nullable: Nullable, plain: Plain) {";
    check(
        "",
        head,
        &[
            ("bare", true),
            ("unmarked", false),
            ("shadowed", true),
            ("nullable", true),
            ("plain", false),
        ],
    );
    let inside = "class Plain
class Scope {
    operator fun Plain.iterator(): Iterator<Int> = TODO()
    fun f(plain: Plain) {";
    check("", inside, &[("plain", true)]);
}

/// REQ-9340: a Java method is an operator to Kotlin.
#[test]
fn for_takes_java_methods_as_operators() {
    let java = "public class J {
    public Steps iterator() { return null; }
    public static class Steps { public boolean hasNext() { return true; } public int next() { return 1; } }
    public static class Half { public Object iterator() { return null; } }
    public static class Boxed { public Maybe iterator() { return null; } }
    public static class Maybe { public Boolean hasNext() { return true; } public int next() { return 1; } }
    public static java.util.List<String> all() { return null; }
}";
    check(
        java,
        "fun f(j: J, half: J.Half, boxed: J.Boxed) {",
        &[
            ("j", true),
            ("half", false),
            ("boxed", false),
            ("J.all()", true),
        ],
    );
}

/// REQ-8773, REQ-9340: a value in parentheses has the members and the
/// templates of the value.
#[test]
fn a_receiver_in_parentheses_is_the_value_in_them() {
    for (language, text) in [
        (
            Kotlin,
            "class Box { val size = 1 }\nfun f(b: Box) {\n    (b).|\n}",
        ),
        (
            Kotlin,
            "class Box { val size = 1 }\nfun f(b: Any) {\n    ((b as Box)).|\n}",
        ),
        (
            Java,
            "class Box { int size; void f(Box b) {\n    (b).|\n} }",
        ),
        (
            Java,
            "class Box { int size; void f(Object b) {\n    int n = ((Box) b).|;\n} }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
        db.seal_workspace();
        let at = u32::try_from(text.find('|').unwrap()).unwrap();
        let found = completion(db.db(), file, at.into());
        let labels: Vec<&str> = found.items.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.contains(&"size"), "{text}: {labels:?}");
        assert_eq!(
            labels.contains(&"let"),
            language == Kotlin,
            "{text}: {labels:?}"
        );
    }
}
