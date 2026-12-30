//! verdict: kotlinc 2.5.0 reject h=b7c266fdc6f1d745 UNSAFE_CALL@16:14 UNSAFE_CALL@20:14 UNSAFE_CALL@31:13 UNSAFE_CALL@36:13 UNSAFE_CALL@44:13 UNSAFE_CALL@49:13 INITIALIZER_TYPE_MISMATCH@54:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Order {
    val expired: Boolean?
    fun notExpired(): Boolean
    fun doSomething()
}

fun elvisBoolean(o: Any) {
    val order = o as? Order
    if (order?.expired ?: false) order.doSomething()
    if (order?.notExpired() ?: false) order.doSomething()
    if (order?.expired ?: true) {
        order.doSomething() //~ K12004 elvis-boolean-near-miss
    } else order.doSomething()
    if (order?.notExpired() ?: true) { } else order.doSomething()
    if (order?.expired ?: false) { } else {
        order.doSomething() //~ K12004 elvis-boolean-near-miss
    }
}

fun nullableBoolean(o: Boolean?) {
    if (o ?: false) o.hashCode()
    if (o ?: true) { } else o.hashCode()
}

fun conditionalArgument(x: List<String>?, y: Int?): Int {
    x?.get(y!! - 1)
    return y.inc() //~ K12004 safe-call
}

fun conditionalSecondArgument(x: List<String>?, y: Int?): Int {
    x?.subList(y!! - 1, y)
    return y.inc() //~ K12004 safe-call
}

fun maybe(x: String): String? = x

fun conditionalChain(x: String?, y: Int?): Int {
    maybe(x!!)?.subSequence(y!!, x.length)?.length
    println(x.length)
    return y.inc() //~ K12004 safe-call
}

fun elvisNull(s: String?): Int {
    val t = s ?: null
    return t.length //~ K12004 elvis-null-fallback
}

fun elvisIncompatible(x: Long?) {
    var a = x ?: (fun() {} ?: fun() {})
    val n: Long = a //~ K08001 elvis-result-type
    println(n)
}
