//! verdict: kotlinc 2.5.0 reject h=8ab83c152ed806c6 UNRESOLVED_REFERENCE@48:28 UNRESOLVED_REFERENCE@51:32 UNRESOLVED_REFERENCE@54:35 UNRESOLVED_REFERENCE@57:35 UNRESOLVED_REFERENCE@62:19 UNRESOLVED_REFERENCE@68:19 UNRESOLVED_REFERENCE@72:32 UNRESOLVED_REFERENCE@76:19 UNRESOLVED_REFERENCE@81:32
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

class Foo {
    fun bar(): Int = 1
}

@OptIn(ExperimentalContracts::class)
fun isFoo(x: Any): Boolean {
    contract { returns(true) implies (x is Foo) }
    return x is Foo
}

@OptIn(ExperimentalContracts::class)
fun isNotFoo(x: Any): Boolean {
    contract { returns(false) implies (x is Foo) }
    return x !is Foo
}

@OptIn(ExperimentalContracts::class)
fun asFooOrNull(x: Any): Foo? {
    contract { returnsNotNull() implies (x is Foo) }
    return x as? Foo
}

@OptIn(ExperimentalContracts::class)
fun nullWhenFoo(x: Any): Int? {
    contract { returns(null) implies (x is Foo) }
    return if (x is Foo) null else 1
}

@OptIn(ExperimentalContracts::class)
fun maybeBoolFalse(x: Any): Boolean? {
    contract { returns(false) implies (x is Foo) }
    return if (x is Foo) false else null
}

@OptIn(ExperimentalContracts::class)
fun maybeBoolTrue(x: Any): Boolean? {
    contract { returns(true) implies (x is Foo) }
    return if (x is Foo) true else null
}

fun wrongElseOfReturnsTrue(x: Any): Int =
    if (isFoo(x)) 0 else x.bar() //~ K06004 wrong-branch-returns-true

fun wrongElseOfReturnsFalse(x: Any): Int =
    if (!isNotFoo(x)) 0 else x.bar() //~ K06004 wrong-branch-returns-false

fun wrongNullOfReturnsNotNull(x: Any): Int =
    if (asFooOrNull(x) == null) x.bar() else 0 //~ K06004 wrong-branch-returns-not-null

fun wrongNotNullOfReturnsNull(x: Any): Int =
    if (nullWhenFoo(x) != null) x.bar() else 0 //~ K06004 wrong-branch-returns-null

fun nullableBoolWhenTrueDoesNotImplyFalse(x: Any): Int =
    when (maybeBoolFalse(x)) {
        true -> 0
        else -> x.bar() //~ K06004 nullable-bool-when-true-failed
    }

fun nullableBoolWhenFalseDoesNotImplyTrue(x: Any): Int =
    when (maybeBoolTrue(x)) {
        false -> 0
        else -> x.bar() //~ K06004 nullable-bool-when-false-failed
    }

inline fun <reified T> wrongReifiedNullableTypeTest(x: Any): Int =
    if (asFooOrNull(x) is T) x.bar() else 0 //~ K06004 reified-nullable-type-test

inline fun <reified T> wrongWhenReifiedNullableTypeTest(x: Any): Int =
    when (asFooOrNull(x)) {
        is T -> x.bar() //~ K06004 when-reified-nullable-type-test
        else -> 0
    }

inline fun <reified T : Foo?> wrongReifiedExplicitNullableBoundTypeTest(x: Any): Int =
    if (asFooOrNull(x) is T) x.bar() else 0 //~ K06004 reified-nullable-bound-type-test
