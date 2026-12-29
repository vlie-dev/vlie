//! verdict: kotlinc 2.4.20 accept h=b7a853ef5b612c08
//! expect: none
//! tests: K06004 source-function-contract
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Checks.kt =====
package lib

import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

class Foo {
    fun bar(): Int = 1
}

@OptIn(ExperimentalContracts::class)
fun ensureFoo(x: Any?) {
    contract { returns() implies (x is Foo) }
    if (x !is Foo) throw IllegalArgumentException()
}

@OptIn(ExperimentalContracts::class)
fun isFoo(x: Any?): Boolean {
    contract { returns(true) implies (x is Foo) }
    return x is Foo
}

@OptIn(ExperimentalContracts::class)
fun isNotFoo(x: Any?): Boolean {
    contract { returns(false) implies (x is Foo) }
    return x !is Foo
}

@OptIn(ExperimentalContracts::class)
fun asFooOrNull(x: Any?): Foo? {
    contract { returnsNotNull() implies (x is Foo) }
    return x as? Foo
}

@OptIn(ExperimentalContracts::class)
fun nullWhenFoo(x: Any?): Int? {
    contract { returns(null) implies (x is Foo) }
    return if (x is Foo) null else 1
}

open class Base {
    @OptIn(ExperimentalContracts::class)
    fun isSub(): Boolean {
        contract { returns(true) implies (this@Base is Sub) }
        return this is Sub
    }
}

class Sub : Base() {
    fun subOnly(): Int = 2
}

class Guard {
    @OptIn(ExperimentalContracts::class)
    fun ensureFooMember(x: Any?) {
        contract { returns() implies (x is Foo) }
        if (x !is Foo) throw IllegalArgumentException()
    }
}

class Checker<T : Any> {
    @OptIn(ExperimentalContracts::class)
    fun ensureNotNull(x: T?) {
        contract { returns() implies (x != null) }
        if (x == null) throw IllegalArgumentException()
    }
}

open class Box<T> {
    @OptIn(ExperimentalContracts::class)
    fun isLeaf(): Boolean {
        contract { returns(true) implies (this@Box is Leaf<T>) }
        return this is Leaf<*>
    }
}

class Leaf<T>(val value: T) : Box<T>() {
    fun leafOnly(): Int = 3
}

@OptIn(ExperimentalContracts::class)
fun <T> Box<T>.isLeafExt(): Boolean {
    contract { returns(true) implies (this@isLeafExt is Leaf<T>) }
    return this is Leaf<*>
}

@OptIn(ExperimentalContracts::class)
fun Any?.isFooExt(): Boolean {
    contract { returns(true) implies (this@isFooExt is Foo) }
    return this is Foo
}

@OptIn(ExperimentalContracts::class)
inline fun <reified T> ensureType(x: Any?) {
    contract { returns() implies (x is T) }
    if (x !is T) throw IllegalArgumentException()
}

@OptIn(ExperimentalContracts::class)
fun checkBoth(a: Any?, b: Any?) {
    contract { returns() implies (a is Foo && b != null) }
    if (a !is Foo || b == null) throw IllegalArgumentException()
}

@OptIn(ExperimentalContracts::class)
fun runOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}
// ===== file: app/Use.kt =====
package app

import lib.Base
import lib.Box
import lib.Checker
import lib.Foo
import lib.Guard
import lib.asFooOrNull
import lib.checkBoth
import lib.ensureFoo
import lib.ensureType
import lib.isFoo
import lib.isFooExt
import lib.isLeafExt
import lib.isNotFoo
import lib.nullWhenFoo
import lib.runOnce

fun useReturnsNormal(x: Any?): Int {
    ensureFoo(x)
    return x.bar()
}

fun useReturnsTrue(x: Any?): Int {
    if (isFoo(x)) {
        return x.bar()
    }
    return 0
}

fun useReturnsFalse(x: Any?): Int {
    if (!isNotFoo(x)) {
        return x.bar()
    }
    return 0
}

fun useReturnsNotNullCheck(x: Any?): Int {
    if (asFooOrNull(x) != null) {
        return x.bar()
    }
    return 0
}

fun useReturnsNotNullElvis(x: Any?): Int {
    asFooOrNull(x) ?: return 0
    return x.bar()
}

fun useReturnsNotNullSafeCall(x: Any?): Int? =
    asFooOrNull(x)?.let { x.bar() }

fun useReturnsNotNullAssert(x: Any?): Int {
    asFooOrNull(x)!!
    return x.bar()
}

fun useReturnsNotNullTypeTest(x: Any?): Int {
    if (asFooOrNull(x) is Foo) {
        return x.bar()
    }
    return 0
}

fun useReturnsNotNullWhenTypeTest(x: Any?): Int =
    when (asFooOrNull(x)) {
        is Foo -> x.bar()
        else -> 0
    }

inline fun <reified T : Any> useReturnsNotNullReifiedNonNullTypeTest(x: Any?): Int =
    if (asFooOrNull(x) is T) x.bar() else 0

inline fun <reified T : Any> useReturnsNotNullWhenReifiedNonNullTypeTest(x: Any?): Int =
    when (asFooOrNull(x)) {
        is T -> x.bar()
        else -> 0
    }

fun useReturnsNullCheck(x: Any?): Int {
    if (nullWhenFoo(x) == null) {
        return x.bar()
    }
    return 0
}

fun useReturnsNullEarlyReturn(x: Any?): Int {
    if (nullWhenFoo(x) != null) return 0
    return x.bar()
}

fun useReturnsNullWhen(x: Any?): Int =
    when (nullWhenFoo(x)) {
        null -> x.bar()
        else -> 0
    }

fun useReturnsNullElvisFallback(x: Any?): Int =
    nullWhenFoo(x) ?: x.bar()

fun useMemberReceiverContract(b: Base): Int =
    if (b.isSub()) b.subOnly() else 0

fun useMemberParamContract(g: Guard, x: Any?): Int {
    g.ensureFooMember(x)
    return x.bar()
}

fun useGenericMemberContract(c: Checker<String>, s: String?): Int {
    c.ensureNotNull(s)
    return s.length
}

fun useGenericClassMemberContract(b: Box<String>): Int =
    if (b.isLeaf()) b.leafOnly() else 0

fun useGenericExtReceiverContract(b: Box<String>): Int =
    if (b.isLeafExt()) b.value.length else 0

fun useReceiverExtension(x: Any?): Int {
    if (x.isFooExt()) {
        return x.bar()
    }
    return 0
}

fun useGenericReified(x: Any?): Int {
    ensureType<String>(x)
    return x.length
}

fun useNamedArgsAndConjunction(x: Any?, s: String?): Int {
    checkBoth(b = s, a = x)
    return x.bar() + s.length
}

fun useSourceCallsInPlaceDefiniteAssignment(): Int {
    val n: Int
    runOnce { n = 1 }
    return n
}

fun useSourceCallsInPlaceStability(x: String?): Int {
    var z = x
    runOnce { z = "ok" }
    if (z != null) {
        return z.length
    }
    return 0
}
