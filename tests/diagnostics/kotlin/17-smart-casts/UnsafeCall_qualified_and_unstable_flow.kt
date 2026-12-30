//! verdict: kotlinc 2.5.0 reject h=0cef2d003af22985 UNSAFE_CALL@42:8 ARGUMENT_TYPE_MISMATCH@56:20 SMARTCAST_IMPOSSIBLE@63:39 SMARTCAST_IMPOSSIBLE@69:39 UNSAFE_CALL@78:14 UNSAFE_CALL@92:60 SMARTCAST_IMPOSSIBLE@100:13 UNRESOLVED_REFERENCE@101:15 UNRESOLVED_REFERENCE@102:27 UNRESOLVED_REFERENCE@103:40 INITIALIZER_TYPE_MISMATCH@112:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.properties.Delegates

class A(val b: Int? = 1, val e: C? = C())
class C(val d: Int? = 2)

fun safeChild(a: A?) {
    require(a?.b != null)
    a.b.inc()
}

fun safeGrandchild(a: A?) {
    require(a?.e?.d != null)
    val k: C = a.e
    val k2: Int = a.e.d
    println(k2)
}

fun safeChildCondition(a: A?) {
    val t = a?.b != null
    require(t)
    a.b.inc()
}

fun assertedChild(a: A?) {
    require(a!!.b != null)
    a.b.inc()
}

fun assertedGrandchild(a: A?) {
    require(a!!.e!!.d != null)
    val k: C = a.e
    val k2: Int = a.e.d
    println(k2)
}

fun assertedDifferentChild(a: A?) {
    require(a!!.b != null)
    a.e.d //~ K12004 asserted-other-property
}

fun localClass() {
    data class Stat(val link: String? = null)
    var stat = Stat()
    if (stat.link != null) takeString(stat.link)
}

fun localClassWrite() {
    data class Stat(val link: String? = null)
    var stat = Stat()
    if (stat.link != null) {
        stat = Stat()
        takeString(stat.link) //~ K11003 local-class-receiver-write
    }
}

fun localMutable() {
    data class Stat(var link: String?)
    val stat = Stat(null)
    if (stat.link != null) takeString(stat.link) //~ K17001 local-class-property
}

fun localGetter(text: String?) {
    class Stat(val stored: String?) { val link: String? get() = stored }
    val stat = Stat(text)
    if (stat.link != null) takeString(stat.link) //~ K17002 local-class-getter
}

fun takeString(link: String) {}

class Distinct(val x: String?) {
    fun subjectless(other: Distinct) {
        when {
            x == null && other.x == null -> "1"
            x.length > 0 -> "2" //~ K12004 distinct-property-receivers
        }
    }
}

fun stableWhen(s: String?): Int {
    if (s == null) return 0
    return when (s) { "abc" -> s; else -> "xyz" }.length
}

var shared: String? = null

fun unstableWhen(): Int {
    if (shared == null) return 0
    return when (shared) { "abc" -> shared; else -> "xyz" }.length //~ K12004 unstable-when-result
}

class Bar { fun bar() {} }
class Foo(var x: Any) {
    init {
        if (x is Bar) {
            val y = x
            x.bar() //~ K17001 unstable-copy
            y.bar() //~ K06004 unstable-copy-unresolved
            if (y == x) y.bar() //~ K06004 unstable-copy-unresolved
            if (x !is Bar && y != x) y.bar() //~ K06004 unstable-copy-unresolved
        }
    }
}

fun delegatedImplication(foo: Any) {
    var test by Delegates.observable(true) { _, _, _ -> }
    test = foo is String
    if (test) {
        val text: String = foo //~ K08001 delegated-boolean-result
    }
    val plain = foo is String
    if (plain) {
        val text: String = foo
    }
}
