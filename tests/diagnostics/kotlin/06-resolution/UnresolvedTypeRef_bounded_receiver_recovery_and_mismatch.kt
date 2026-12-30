//! tests: K06001 bounded-receiver-recovery-and-mismatch
//! tests: K06004 bounded-receiver-recovery-and-mismatch
//! verdict: kotlinc 2.4.20 reject h=c92cec54cda74d60 UNRESOLVED_REFERENCE@11:10 NONE_APPLICABLE@12:10 UNRESOLVED_REFERENCE_WRONG_RECEIVER@14:60 UNRESOLVED_REFERENCE_WRONG_RECEIVER@18:17 UNRESOLVED_REFERENCE_WRONG_RECEIVER@22:10
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// An unresolved receiver bound recovers without emitting a spurious overload
// ambiguity, while an incompatible bounded receiver rejects an unrelated
// extension or extension-function value.
fun Array<Int>.onlyArray(): Int = 0

fun <C : MissingBound> C.recoverIntersect(ys: Set<Int>) = //~ K06001
    this.intersect(ys)

fun <C : Collection<Int>> C.incompatibleExtension() = this.onlyArray() //~ K06004

fun <C : Collection<Int>> C.incompatibleLocalExtension(): Int {
    fun Array<Int>.localOnly(): Int = 1
    return this.localOnly() //~ K06004
}

fun <C : Collection<Int>> C.incompatibleExtensionValue(onArray: Array<Int>.() -> Int): Int =
    this.onArray() //~ K06011
