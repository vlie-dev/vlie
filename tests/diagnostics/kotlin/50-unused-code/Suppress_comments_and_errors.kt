//! tests: K50001 suppress-comments-and-errors
//! verdict: kotlinc 2.5.0 reject h=8a0f912f2f42aed9 INITIALIZER_TYPE_MISMATCH@20:18
// ===== file: lib/Lib.kt =====
package lib
class A
class B
class C
class D

// ===== file: app/Use.kt =====
package app

// noinspection K50001
import lib.A
import lib.B //~ K50001
import lib.C // vlie:ignore K50001
import lib.D // NOSONAR: kotlin:S1128

fun errorsSurviveSuppression(): Int {
    val bad: Int = "text" // vlie:ignore K08001
                // ^^^^^^ K08001
    return bad
}
