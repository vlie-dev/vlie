// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests covering `change_signature::default_check`:
//! written type forms, synthetic detached inference, well-typedness, `super`
//! checks, type-parameter subtyping, scope resolution, non-local jumps and
//! returns, suspending calls, inline parameter kind and nullability rules,
//! public-inline visibility boundaries, and in-place inline-parameter usage.

use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::Refusal;

use crate::support::added_at;

fn invalid_message(source: &str, index: usize, parameter: &str) -> String {
    match added_at("a.kt", source, index, parameter) {
        Err(TransactionError::Refused(Refusal::InvalidDefault(msg))) => msg.to_string(),
        other => panic!("expected Refusal::InvalidDefault for `{parameter}`, got {other:?}"),
    }
}

#[test]
fn written_type_forms_accept_all_five_kotlin_type_syntax_kinds() {
    let source = "fun <T> f(a: T & Any) {}";
    for param in [
        "b: Int = 1",
        "b: Int? = null",
        "b: (Int) -> Int = { it }",
        "b: (Int) = 1",
        "b: T & Any = a",
    ] {
        let actual =
            added_at("a.kt", source, 1, param).unwrap_or_else(|err| panic!("{param}: {err}"));
        assert_eq!(
            actual,
            source.replace("a: T & Any)", &format!("a: T & Any, {param})"))
        );
    }
}

#[test]
fn detached_inference_handles_prior_defaults_comments_multiline_parens_and_backticks() {
    // Prior parameter with a default value and a line comment above it.
    let commented = "fun f(\n    // leading comment\n    a: Int = 10,\n) {}";
    let actual = added_at("a.kt", commented, 1, "b: Int = a + 1").unwrap();
    assert!(actual.contains("b: Int = a + 1"), "{actual}");

    // Multiline default expression, parenthesized expression, and backtick-escaped name.
    let simple = "fun f(a: Int) {}";
    for param in [
        "b: Int = a +\n    2",
        "b: Int = ((a + 1))",
        "`in`: Int = a",
        "`class`: String = \"$a\"",
    ] {
        let actual =
            added_at("a.kt", simple, 1, param).unwrap_or_else(|err| panic!("{param}: {err}"));
        assert_eq!(
            actual,
            simple.replace("a: Int)", &format!("a: Int, {param})"))
        );
    }
}

#[test]
fn object_expression_refused_by_detached_inference_with_reason() {
    let source = "fun f(a: Int) {}";
    let msg = invalid_message(
        source,
        1,
        "b: Any = object : Runnable { override fun run() {} }",
    );
    assert!(
        msg.contains("declares a class"),
        "unexpected message: {msg}"
    );
}

#[test]
fn type_mismatches_and_unresolved_references_refused() {
    let source = "fun f(a: Int) {}";
    for param in [
        "b: Int = \"wrong\"",
        "b: String = 42",
        "b: Int = null",
        "b: String = null",
        "b: Int = 1L",
        "b: Int = 2147483648",
        "b: Byte = 128",
        "b: Double = 1",
        "b: Boolean = 0",
        "b: Int = unknownVal",
        "b: Int = unknownFun()",
        "b: Int = \"x\".unknownMethod()",
        "b: Int = a.toString()",
        "b: () -> Int = { \"nope\" }",
        "b: () -> Unit = { unknownFun() }",
        "b: (Int) -> Int = { x, y -> x }",
        "b: Int = { 1 }",
    ] {
        let msg = invalid_message(source, 1, param);
        assert!(!msg.is_empty(), "{param}");
    }
}

#[test]
fn super_refused_in_top_level_function_but_allowed_in_member_function() {
    let top_level = "fun f(a: Int) {}";
    let msg = invalid_message(top_level, 1, "b: String = super.toString()");
    assert!(
        msg.contains("no class is around the function for `super`"),
        "unexpected message: {msg}"
    );

    let member =
        "open class Base { open fun seed(): Int = 1 }\nclass Sub : Base() { fun f(a: Int) {} }";
    let ok = added_at("a.kt", member, 1, "b: Int = super.seed()").unwrap();
    assert_eq!(
        ok,
        member.replace("f(a: Int)", "f(a: Int, b: Int = super.seed())")
    );
}

#[test]
fn type_parameter_subtyping_enforced_in_declaration_scope() {
    let two_params = "fun <T, U> f(a: T) {}";
    assert!(added_at("a.kt", two_params, 1, "b: T = a").is_ok());
    assert!(added_at("a.kt", two_params, 1, "b: T? = null").is_ok());

    let mismatch = invalid_message(two_params, 1, "b: U = a");
    assert!(
        mismatch.contains("its type isn't that of the parameter"),
        "unexpected message: {mismatch}"
    );
    let _ = invalid_message(two_params, 1, "b: T = null");
    let _ = invalid_message(two_params, 1, "b: T = 1");

    let bounded = "fun <T : Number> f(a: T) {}";
    assert!(added_at("a.kt", bounded, 1, "b: Number = a").is_ok());
    let bound_err = invalid_message(bounded, 1, "b: T = 1");
    assert!(
        bound_err.contains("its type isn't that of the parameter"),
        "unexpected message: {bound_err}"
    );
}

#[test]
fn scope_resolution_covers_top_level_companion_member_inherited_and_this() {
    let source = "val topVal = 10
fun topFun() = 20
open class Base { protected val inherited = 30 }
class Owner<K>(private val field: K) : Base() {
    private fun secret() = 40
    companion object {
        const val CONST = 50
        fun helper() = 60
    }
    fun <T> List<T>.f(a: T) {}
}";

    for param in [
        "b: Int = topVal + topFun()",
        "b: Int = inherited + secret()",
        "b: Int = CONST + helper()",
        "b: K = field",
        "b: T = a",
        "b: Int = size",
        "b: List<T> = this",
        "b: Owner<K> = this@Owner",
    ] {
        assert!(
            added_at("a.kt", source, 1, param).is_ok(),
            "expected valid default `{param}`"
        );
    }

    for bad in [
        "b: T = field",
        "b: K = a",
        "b: Owner<K> = this",
        "b: List<K> = this",
    ] {
        let _ = invalid_message(source, 1, bad);
    }
}

#[test]
fn local_functions_local_vals_and_control_flow_in_defaults_allowed() {
    let source = "fun f(a: Int) {}";
    for param in [
        "b: Int = if (a > 0) a else 0",
        "b: Int = when (a) { 0 -> 1; else -> a }",
        "b: Int = run { val x = a + 1; x * 2 }",
        "b: Int = run { fun step(n: Int): Int { return n + 1 }; step(a) }",
        "b: Int = throw IllegalStateException()",
        "b: () -> Int = fun(): Int { return a }",
    ] {
        assert!(
            added_at("a.kt", source, 1, param).is_ok(),
            "expected valid default `{param}`"
        );
    }
}

#[test]
fn non_local_returns_and_jumps_refused_while_local_ones_allowed() {
    let source = "inline fun <R> inlined(block: () -> R): R = block()\nfun f(a: Int) {}";

    for bad in [
        "b: Int = inlined { return }",
        "b: Int = inlined { return@f 1 }",
        "b: Int = inlined { return@added 1 }",
        "b: Int = inlined { return@missing 1 }",
        "b: () -> Unit = { break }",
        "b: () -> Unit = { continue }",
        "b: () -> Unit = { while (true) { break@missing } }",
        "b: () -> Unit = { while (true) { continue@missing } }",
    ] {
        let msg = invalid_message(source, 1, bad);
        assert!(
            msg.contains("returns or jumps out of the value"),
            "{bad}: {msg}"
        );
    }

    for good in [
        "b: Int = inlined { return@inlined 1 }",
        "b: () -> Unit = fun() { return }",
        "b: () -> Unit = { while (true) { break } }",
        "b: () -> Unit = { while (true) { continue } }",
        "b: () -> Unit = { loop@ while (true) { while (true) { continue@loop } } }",
        "b: () -> Unit = { loop@ while (true) { while (true) { break@loop } } }",
    ] {
        assert!(
            added_at("a.kt", source, 1, good).is_ok(),
            "expected valid jump/return in `{good}`"
        );
    }
}

#[test]
fn suspend_calls_refused_outside_suspending_lambdas_even_on_suspend_function() {
    let template = "suspend fun work() = 1
inline fun <R> inlined(block: () -> R): R = block()
MODfun f(a: Int) {}";

    for modifier in ["", "suspend "] {
        let source = template.replace("MOD", modifier);

        for bad in ["b: Int = work()", "b: Int = inlined { work() }"] {
            let msg = invalid_message(&source, 1, bad);
            assert!(
                msg.contains("calls a suspending function"),
                "{modifier}{bad}: {msg}"
            );
        }

        for good in [
            "b: suspend () -> Int = { work() }",
            "b: suspend () -> Int = { inlined { work() } }",
        ] {
            assert!(
                added_at("a.kt", &source, 1, good).is_ok(),
                "expected valid suspending lambda `{modifier}{good}`"
            );
        }
    }
}

#[test]
fn invoking_suspend_function_parameter_checked_as_suspending_call() {
    let source = "suspend fun f(s: suspend () -> Int) {}";

    let msg = invalid_message(source, 1, "b: Int = s()");
    assert!(
        msg.contains("calls a suspending function"),
        "unexpected message: {msg}"
    );

    assert!(added_at("a.kt", source, 1, "b: suspend () -> Int = { s() }").is_ok());

    // A local non-suspending function value shadowing the suspending parameter `s`
    // is not a suspending call and must be accepted.
    let shadowed_source =
        "fun <R> runLocal(block: () -> R): R = block()\nsuspend fun f(s: suspend () -> Int) {}";
    assert!(
        added_at(
            "a.kt",
            shadowed_source,
            1,
            "b: Int = runLocal { val s: () -> Int = { 1 }; s() }"
        )
        .is_ok()
    );
}

#[test]
fn inline_function_parameter_nullability_and_callable_kind_rules() {
    let source = "val stored: () -> Int = { 1 }
fun openFun() = 1
inline fun f(a: () -> Int) {}";

    // Nullable inline function parameter requires `noinline`.
    let null_msg = invalid_message(source, 1, "b: (() -> Int)? = null");
    assert!(
        null_msg.contains("can't be nullable"),
        "unexpected message: {null_msg}"
    );
    assert!(added_at("a.kt", source, 1, "noinline b: (() -> Int)? = null").is_ok());

    // Inline function parameter accepts only lambda, anonymous function, or callable ref.
    for bad in ["b: () -> Int = stored", "b: () -> Int = a"] {
        let msg = invalid_message(source, 1, bad);
        assert!(
            msg.contains("takes a lambda, an anonymous function or a callable reference"),
            "{bad}: {msg}"
        );
    }

    for good in [
        "b: () -> Int = { 1 }",
        "b: () -> Int = ({ 1 })",
        "b: () -> Int = fun() = 1",
        "b: () -> Int = ::openFun",
        "noinline b: () -> Int = stored",
    ] {
        assert!(
            added_at("a.kt", source, 1, good).is_ok(),
            "expected valid inline default `{good}`"
        );
    }
}

#[test]
fn public_inline_visibility_refuses_non_public_declarations() {
    let top_level = "private fun privFun() = 1
internal fun intFun() = 2
private val privVal = 3
internal val intVal = 4
private const val PRIV_CONST = 5
private class PrivClass
internal class IntClass
@PublishedApi internal fun pubApiFun() = 6
@PublishedApi internal class PubApiClass
fun pubFun() = 7
inline fun f(a: Int) {}";

    for bad in [
        "b: Int = privFun()",
        "b: Int = intFun()",
        "b: Int = privVal",
        "b: Int = intVal",
        "b: Int = PRIV_CONST",
        "b: Any = PrivClass()",
        "b: Any = IntClass()",
        "b: String = \"$intVal\"",
    ] {
        let msg = invalid_message(top_level, 1, bad);
        assert!(msg.contains("public and inline"), "{bad}: {msg}");
    }

    for good in [
        "b: Int = pubFun()",
        "b: Int = pubApiFun()",
        "b: Any = PubApiClass()",
    ] {
        assert!(
            added_at("a.kt", top_level, 1, good).is_ok(),
            "expected public/published default `{good}`"
        );
    }

    // Protected member in a public class is also forbidden from a public inline default.
    let member = "open class Host {
    protected fun protFun() = 1
    private val privProp = 2
    inline fun f(a: Int) = a
}";
    for bad in ["b: Int = protFun()", "b: Int = privProp"] {
        let msg = invalid_message(member, 1, bad);
        assert!(msg.contains("public and inline"), "{bad}: {msg}");
    }
}

#[test]
fn non_public_inline_and_published_api_inline_visibility_boundaries() {
    // Private and internal inline functions may reference non-public declarations.
    for modifier in ["private ", "internal "] {
        let source = format!(
            "private fun hidden() = 1\ninternal val inside = 2\n{modifier}inline fun f(a: Int) {{}}"
        );
        assert!(added_at("a.kt", &source, 1, "b: Int = hidden() + inside").is_ok());
    }

    // Inline function inside a private or internal class (or nested inside a private outer class).
    for container in [
        "private class C { private val q = 1; inline fun f(a: Int) = a }",
        "internal class C { private val q = 1; inline fun f(a: Int) = a }",
        "private class Outer { class Inner { private val q = 1; inline fun f(a: Int) = a } }",
    ] {
        assert!(
            added_at("a.kt", container, 1, "b: Int = q").is_ok(),
            "{container}"
        );
    }

    // `@PublishedApi internal inline fun` and `protected inline fun` in a public class ARE public API.
    let published_inline =
        "private fun hidden() = 1\n@PublishedApi internal inline fun f(a: Int) {}";
    let msg = invalid_message(published_inline, 1, "b: Int = hidden()");
    assert!(msg.contains("public and inline"), "{msg}");

    let protected_inline =
        "open class Host { private fun hidden() = 1; protected inline fun f(a: Int) {} }";
    let msg = invalid_message(protected_inline, 1, "b: Int = hidden()");
    assert!(msg.contains("public and inline"), "{msg}");

    // Non-inline public function may reference private and internal declarations freely.
    let non_inline = "private fun hidden() = 1\ninternal val inside = 2\nfun f(a: Int) {}";
    assert!(added_at("a.kt", non_inline, 1, "b: Int = hidden() + inside").is_ok());
}

#[test]
fn inline_parameter_reads_must_occur_in_place() {
    let source = "inline fun <R> inlined(block: () -> R): R = block()
fun defer(block: () -> Int): Int = block()
inline fun f(a: () -> Int, crossinline c: () -> Int, noinline n: () -> Int) {}";

    // Direct call and call inside an inlined lambda are allowed for `a`.
    for good in [
        "b: Int = a()",
        "b: Int = inlined { a() }",
        // `crossinline` parameter may be called inside non-inlined lambdas.
        "noinline b: () -> Int = { c() }",
        "b: Int = defer { c() }",
        // `noinline` parameter may be passed as a value or captured freely.
        "noinline b: () -> Int = n",
        "noinline b: () -> Int = { n() }",
    ] {
        assert!(
            added_at("a.kt", source, 3, good).is_ok(),
            "expected valid inline-param usage `{good}`"
        );
    }

    // Storing or capturing an inline parameter in a non-inlined context is refused.
    for (bad, expected_param) in [
        ("noinline b: () -> Int = a", "`a`"),
        ("noinline b: () -> Int = { a() }", "`a`"),
        ("b: Int = defer { a() }", "`a`"),
        ("noinline b: () -> Int = fun() = a()", "`a`"),
        ("noinline b: () -> Int = c", "`c`"),
    ] {
        let msg = invalid_message(source, 3, bad);
        assert!(
            msg.contains("can only be called where it is inlined") && msg.contains(expected_param),
            "{bad}: {msg}"
        );
    }
}

#[test]
fn target_typed_literals_sam_conversions_and_nullable_expressions() {
    let source = "val maybe: Int? = null\nfun f(a: Int) {}";
    for param in [
        "b: Long = 1",
        "b: Long = 2147483648",
        "b: Byte = 127",
        "b: Short = -1",
        "b: Any = 1",
        "b: Number = 1",
        "b: Int? = null",
        "b: Int = maybe ?: a",
        "b: Int = try { a } catch (e: Exception) { 0 }",
        "b: String = \"$a\"",
        "b: (Int) -> Int = { it + a }",
        "b: (Int) -> Unit = {}",
        "b: Runnable = Runnable { a + 1 }",
    ] {
        assert!(
            added_at("a.kt", source, 1, param).is_ok(),
            "expected valid target-typed default `{param}`"
        );
    }
}

#[test]
fn middle_insertion_sees_all_prior_parameters_with_their_declared_types() {
    let pair = "fun f(a: Int, z: String) {}";
    assert!(added_at("a.kt", pair, 1, "b: Int = a").is_ok());
    let _ = invalid_message(pair, 1, "b: String = a");

    let triple = "fun f(a: Int, b: String, c: Boolean) {}";
    assert!(added_at("a.kt", triple, 2, "d: Int = a + b.length").is_ok());
    let _ = invalid_message(triple, 2, "d: Boolean = a + b.length");
}

#[test]
fn non_inline_function_skips_inline_parameter_restrictions() {
    let source = "val stored: () -> Int = { 1 }\nfun f(a: () -> Int) {}";
    for param in [
        "b: (() -> Int)? = null",
        "b: () -> Int = stored",
        "b: () -> Int = a",
        "b: () -> Int = { a() }",
        "b: () -> Int = fun() = a()",
    ] {
        assert!(
            added_at("a.kt", source, 1, param).is_ok(),
            "non-inline function should allow `{param}`"
        );
    }
}

#[test]
fn public_inline_refuses_public_members_of_non_public_enclosing_classes() {
    let source = "private object PrivateHelper { fun value() = 1 }
internal class InternalHolder { fun value() = 2 }
@PublishedApi internal object PublishedHelper { fun value() = 3 }
inline fun f(a: Int) {}";

    for bad in [
        "b: Int = PrivateHelper.value()",
        "b: Int = InternalHolder().value()",
    ] {
        let msg = invalid_message(source, 1, bad);
        assert!(msg.contains("public and inline"), "{bad}: {msg}");
    }

    assert!(added_at("a.kt", source, 1, "b: Int = PublishedHelper.value()").is_ok());
}

#[test]
fn nested_inlined_lambdas_and_multiple_inline_parameters_checked() {
    let source = "inline fun <R> inlined(block: () -> R): R = block()
fun defer(block: () -> Int): Int = block()
inline fun f(first: () -> Int, second: () -> Int) {}";

    // Nested inlined lambdas keep both inline parameters in place.
    assert!(
        added_at(
            "a.kt",
            source,
            2,
            "b: Int = inlined { inlined { first() + second() } }"
        )
        .is_ok()
    );

    // Capturing the second inline parameter in a non-inlined call is still refused.
    let msg = invalid_message(source, 2, "b: Int = inlined { defer { second() } }");
    assert!(
        msg.contains("can only be called where it is inlined") && msg.contains("`second`"),
        "unexpected message: {msg}"
    );
}

#[test]
fn suspend_member_calls_and_super_calls_checked_in_class_scope() {
    let source = "open class Base {
    open suspend fun fetch(): Int = 1
    open fun syncVal(): Int = 2
}
class Derived : Base() {
    suspend fun f(a: Int) {}
}";

    // Calling a suspending member or `super.fetch()` directly in a default is refused.
    for bad in ["b: Int = fetch()", "b: Int = super.fetch()"] {
        let msg = invalid_message(source, 1, bad);
        assert!(msg.contains("calls a suspending function"), "{bad}: {msg}");
    }

    // Inside a suspending lambda, both suspending member calls and `super.fetch()` succeed.
    for good in [
        "b: Int = super.syncVal()",
        "b: suspend () -> Int = { fetch() }",
        "b: suspend () -> Int = { super.fetch() }",
    ] {
        assert!(
            added_at("a.kt", source, 1, good).is_ok(),
            "expected valid member default `{good}`"
        );
    }
}
