//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7444f00105398d04 SENSELESS_COMPARISON@21:21 SENSELESS_COMPARISON@34:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Near misses of a write after a closure: the write is on another branch, or
// the closure runs in place, or no write can follow it.
fun take(i: Int) {}
fun later(b: () -> Unit): () -> Unit = b

fun otherEntry(p: Int?, b: Int): Int {
    var x: Int? = p
    when (b) { 1 -> later { if (x != null) take(x) }
        2 -> x = 1
        else -> {} }
    return 0
}

fun writtenInALoop(p: Int?, n: Int): Int {
    var x: Int? = p
    for (i in 0..n) { x = i
        later { if (x != null) take(x) } }
    return 0
}

fun otherBranchOfALoop(p: Int?, n: Int): Int {
    var x: Int? = p
    for (i in 0..n) { if (i == 1) x = i else later { if (x != null) take(x) } }
    return 0
}

fun declaredInTheLoop(p: Int?, n: Int): Int {
    for (i in 0..n) { var x: Int? = p
        x = i
        later { if (x != null) take(x) } }
    return 0
}

fun otherCatch(p: Int?): Int {
    var x: Int? = p
    try { take(1) } catch (e: RuntimeException) { later { if (x != null) take(x) } } catch (e: Exception) { x = null }
    return 0
}

fun objectInitializer(p: Int?): Int {
    var x: Int? = p
    val o = object { init { if (x != null) take(x) } }
    x = null
    return 0
}

fun runsInPlace(p: Int?): Int {
    var x: Int? = p
    run { if (x != null) take(x) }
    x = null
    return 0
}

fun onlyItsOwnWrite(q: () -> Int?): Int {
    var x: Int? = q()
    later { x = 1; take(x) }
    return 0
}
