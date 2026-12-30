//! verdict: kotlinc 2.5.0 reject h=db22d32dbb15b46c SMARTCAST_IMPOSSIBLE@11:33 SMARTCAST_IMPOSSIBLE@18:42 SMARTCAST_IMPOSSIBLE@26:18 SMARTCAST_IMPOSSIBLE@33:39 SMARTCAST_IMPOSSIBLE@39:35 SMARTCAST_IMPOSSIBLE@47:52 SMARTCAST_IMPOSSIBLE@55:42 SMARTCAST_IMPOSSIBLE@63:39 SMARTCAST_IMPOSSIBLE@70:37 SMARTCAST_IMPOSSIBLE@77:41 SMARTCAST_IMPOSSIBLE@85:57 SMARTCAST_IMPOSSIBLE@92:42 SMARTCAST_IMPOSSIBLE@100:35 SMARTCAST_IMPOSSIBLE@107:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A closure that can run later sees the writes on a path from it, which are
// not typed yet where its body is.
fun take(i: Int) {}
fun later(b: () -> Unit): () -> Unit = b

fun writtenAfter(p: Int?): Int {
    var x: Int? = p
    later { if (x != null) take(x) } //~ K17005 written-after-closure
    x = 1
    return 0
}

fun writtenAfterTheBranch(p: Int?, b: Boolean): Int {
    var x: Int? = p
    if (b) { later { if (x != null) take(x) } } else { } //~ K17005 written-after-closure
    x = null
    return 0
}

fun guardedOutside(p: Int?): Int {
    var x: Int? = p
    if (x == null) return 0
    later { take(x) } //~ K17005 written-after-closure
    x = null
    return 0
}

fun writtenInCatch(p: Int?): Int {
    var x: Int? = p
    try { later { if (x != null) take(x) } } catch (e: Exception) { x = null } //~ K17005 written-after-closure
    return 0
}

fun localFunction(p: Int?): Int {
    var x: Int? = p
    fun g() { if (x != null) take(x) } //~ K17005 written-after-closure
    x = null
    g()
    return 0
}

fun objectMethod(p: Int?): Int {
    var x: Int? = p
    val o = object { fun g() { if (x != null) take(x) } } //~ K17005 written-after-closure
    x = null
    o.g()
    return 0
}

fun localClassInitializer(p: Int?): Int {
    var x: Int? = p
    class C { init { if (x != null) take(x) } } //~ K17005 written-after-closure
    x = null
    C()
    return 0
}

fun inPlaceInsideClosure(p: Int?): Int {
    var x: Int? = p
    later { run { if (x != null) take(x) } } //~ K17005 written-after-closure
    x = null
    return 0
}

fun localOfTheOuterClosure(p: Int?): Int {
    later { var x: Int? = p
        later { if (x != null) take(x) } //~ K17005 written-after-closure
        x = null }
    return 0
}

fun writtenInTheOuterClosure(p: Int?): Int {
    var x: Int? = p
    later { later { if (x != null) take(x) } //~ K17005 written-after-closure
        x = null }
    return 0
}

fun aliasOfWrittenSource(q: () -> Int?): Int {
    var s = q()
    val x = s
    later { if (x != null) take(x); if (x != null) take(s) } //~ K17005 written-after-closure
    s = 1
    return 0
}

fun writtenAfterAnExit(p: Int?, b: Boolean): Int {
    var x: Int? = p
    if (b) { later { if (x != null) take(x) }; return 1 } //~ K17005 written-after-closure
    x = null
    return 0
}

fun typeTest(p: Int?): Int {
    var x: Int = 1
    var y: Any = x
    later { if (y is String) take(y.length) } //~ K17005 written-after-closure
    y = "a"
    return 0
}

fun ownWriteAndLaterWrite(q: () -> Int?): Int {
    var x: Int? = q()
    later { x = 1; take(x) } //~ K17005 written-after-closure
    x = null
    return 0
}
