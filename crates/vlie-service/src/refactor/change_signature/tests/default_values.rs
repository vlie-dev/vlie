// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The default values an added parameter can have.

use super::defaults::{added, added_at, no_new_diagnostics};
use super::*;

/// Why `parameter` is refused, or the files with it.
fn outcome(source: &str, parameter: &str) -> String {
    match added(source, parameter) {
        Ok(after) => after,
        Err(TransactionError::Refused(Refusal::InvalidDefault(_))) => "refused".to_owned(),
        Err(other) => format!("{other:?}"),
    }
}

/// Each default is refused with and without a Java caller, which reads it as
/// a constant.
#[test]
fn a_default_of_another_type_is_refused() {
    let kotlin = "fun f(a: Int) {}\nfun g() { f(1) }";
    let java = format!("{kotlin}\n// file: U.java\nclass U {{ void g() {{ AKt.f(3); }} }}");
    for parameter in [
        "b: Int = \"x\"",
        "b: Int = missing()",
        "b: Int = missing",
        "b: Int = null",
        "b: String = null",
        "b: Int = 1L",
        "b: Int = 2147483648",
        "b: Byte = 128",
        "b: Double = 1",
        "b: Boolean = 1",
        "b: Int = \"x\".missing()",
        "b: Int = \"x\".length + missing",
        "b: Int = a.toString()",
        "b: () -> Int = { \"x\" }",
        "b: () -> Unit = { missing() }",
        "b: (Int) -> Int = { x, y -> x }",
        "b: Int = { 1 }",
        "b: Any = super.toString()",
    ] {
        assert_eq!(outcome(kotlin, parameter), "refused", "{parameter}");
        assert_eq!(outcome(&java, parameter), "refused", "{parameter}");
    }
}

#[test]
fn a_default_takes_its_type_from_the_parameter() {
    let source = "fun f(a: Int) {}\nfun g() { f(1) }";
    for parameter in [
        "b: Long = 1",
        "b: Long = 2147483648",
        "b: Byte = 127",
        "b: Short = -1",
        "b: Int? = null",
        "b: Any = 1",
        "b: Number = 1",
        "b: String = \"$a\"",
        "b: Int = a + 1",
        "b: Int = if (a > 0) 1 else 2",
        "b: () -> Int = { a }",
        "b: (Int) -> Int = { it + a }",
        "b: (Int) -> Unit = {}",
        "b: Runnable = Runnable { a + 1 }",
        "b: Int = 1 +\n    2",
        "b: Int = throw IllegalStateException()",
        "b: () -> Int = fun(): Int { return 1 }",
        "b: Int = `in`(a)",
    ] {
        let source = format!("{source}\nfun `in`(a: Int) = a");
        let after = outcome(&source, parameter);
        assert_eq!(
            after,
            source.replacen("a: Int)", &format!("a: Int, {parameter})"), 1),
        );
        no_new_diagnostics(&source, &after);
    }
}

/// The value sees what the declaration does, up to the parameter's place.
#[test]
fn a_default_is_inferred_in_the_scope_of_the_declaration() {
    let member = "open class P { protected val up = 1 }
class C<K>(private val own: K) : P() {
    fun <T> List<T>.f(a: T, z: String) {}
    private fun hidden() = 2
    private fun holds() = true
    companion object { const val LIMIT = 3 }
}";
    let mut wrong = Vec::new();
    for (parameter, fits) in [
        ("b: T = a", true),
        ("b: K = own", true),
        ("b: Int = up", true),
        ("b: Int = hidden() + LIMIT", true),
        ("b: Int = size", true),
        ("b: List<T> = this", true),
        ("b: C<K> = this@C", true),
        ("b: T = own", false),
        ("b: K = a", false),
        ("b: T = null", false),
        ("b: T? = null", true),
        ("b: C<K> = this", false),
        ("b: String = LIMIT", false),
        ("b: T = \"x\"", false),
        ("b: T = 1", false),
        ("b: List<K> = this", false),
        ("b: (T) -> T = { it }", true),
        ("b: (T) -> K = { it }", false),
        ("b: T = if (holds()) a else a", true),
    ] {
        let after = added_at("a.kt", member, Some(1), parameter);
        if after.is_ok() != fits {
            wrong.push(format!("{parameter}: {after:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The parameter after the inserted one has another type than it.
    let source = "fun f(a: Int, z: String) {}";
    assert!(added_at("a.kt", source, Some(1), "b: Int = a").is_ok());
    assert!(added_at("a.kt", source, Some(1), "b: String = a").is_err());
    let source = "fun f(vararg a: Int) {}";
    assert!(added_at("a.kt", source, Some(1), "b: Int = a.size").is_ok());
}

/// A default isn't evaluated inside the function or its coroutine.
#[test]
fn a_default_leaves_no_function_and_suspends_nothing() {
    let source = "suspend fun s() = 1
inline fun <R> inlined(block: () -> R): R = block()
MODIFIERfun f(a: Int) {}";
    for modifier in ["", "suspend "] {
        let source = source.replace("MODIFIER", modifier);
        for (parameter, fits) in [
            ("b: Int = s()", false),
            ("b: Int = inlined { s() }", false),
            ("b: suspend () -> Int = { s() }", true),
            ("b: suspend () -> Int = { inlined { s() } }", true),
            ("b: Int = inlined { return }", false),
            ("b: Int = inlined { return@inlined 1 }", true),
            ("b: Int = inlined { return@f 1 }", false),
            ("b: () -> Unit = fun() { return }", true),
            ("b: () -> Unit = { break }", false),
            ("b: () -> Unit = { while (true) { break } }", true),
            (
                "b: () -> Unit = { out@ while (true) { while (true) { continue@out } } }",
                true,
            ),
            ("b: () -> Unit = { while (true) { break@out } }", false),
        ] {
            let after = added(&source, parameter);
            assert_eq!(after.is_ok(), fits, "{modifier}{parameter}: {after:?}");
        }
    }
}

/// The compiler copies the default of an inline function to its callers.
#[test]
fn a_default_of_a_public_inline_function_names_public_declarations() {
    let source = "MODIFIERinline fun f(a: () -> Int, crossinline c: () -> Int) {}
private fun hidden() = 1
internal val inside = 1
private const val LIMIT = 1
private class Hidden
@PublishedApi internal fun published() = 1
fun open() = 1
inline fun <R> inlined(block: () -> R): R = block()";
    let hidden = [
        "b: Int = hidden()",
        "b: Int = inside",
        "b: Int = LIMIT",
        "b: Any = Hidden()",
        "b: String = \"$inside\"",
    ];
    let public = source.replace("MODIFIER", "");
    for modifier in ["private ", "internal "] {
        let source = source.replace("MODIFIER", modifier);
        for parameter in hidden {
            assert!(added(&source, parameter).is_ok(), "{modifier}{parameter}");
        }
    }
    for parameter in hidden {
        assert_eq!(outcome(&public, parameter), "refused", "{parameter}");
    }
    for (parameter, fits) in [
        ("b: Int = published() + open()", true),
        ("b: Int = a()", true),
        ("b: Int = inlined { a() }", true),
        ("noinline b: () -> Int = { c() }", true),
        ("b: () -> Int = { 1 }", true),
        ("b: () -> Int = ::open", true),
        ("noinline b: () -> Int = { a() }", false),
        ("noinline b: () -> Int = a", false),
        ("b: () -> Int = a", false),
        ("b: (() -> Int)? = null", false),
        ("noinline b: (() -> Int)? = null", true),
    ] {
        let after = added(&public, parameter);
        assert_eq!(after.is_ok(), fits, "{parameter}: {after:?}");
    }
    let member = "class C { protected fun p() = 1; private val q = 1; inline fun f(a: Int) = a }";
    assert_eq!(outcome(member, "b: Int = p()"), "refused");
    assert_eq!(outcome(member, "b: Int = q"), "refused");
    // No code outside the class can call the function.
    let member = member.replace("class C", "private class C");
    assert!(added(&member, "b: Int = q").is_ok());
}

/// The refusal says what is wrong with the value.
#[test]
fn a_refused_default_says_why() {
    let source = "fun f(a: Int) {}";
    for (parameter, reason) in [
        ("b: Int = \"x\"", "String"),
        ("b: Int = missing()", "missing"),
        (
            "b: Any = object : Runnable { override fun run() {} }",
            "declares a class",
        ),
    ] {
        let message = added(source, parameter).unwrap_err().to_string();
        assert!(message.contains(reason), "{parameter}: {message}");
    }
}
