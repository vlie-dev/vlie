//! tests: K32001 beside-suppression-annotation
// ===== file: my.kt =====
package my

annotation class Suppress(vararg val names: String)

// ===== file: use.kt =====
package app

const val NAME = "DIVISION_BY_ZERO"

typealias Quiet = Suppress

@Suppress(names = ["DIVISION_BY_ZERO", "UNUSED"]) val named = 1 / 0
@Suppress(*arrayOf("UNUSED", "DIVISION_BY_ZERO")) val spreadCall = 1 / 0
@Suppress(*["UNUSED", NAME]) val spreadLiteral = 1 / 0
@Suppress(NAME) val constant = 1 / 0
@Suppress("DIVISION" + "_BY_ZERO") val concatenated = 1 / 0
@Suppress("DIVISION_\u0042Y_ZERO") val escaped = 1 / 0
@Suppress("""DIVISION_BY_ZERO""") val raw = 1 / 0
@Suppress("DIVISION_${"BY"}_ZERO") val interpolated = 1 / 0
@kotlin.Suppress("DIVISION_BY_ZERO") val qualified = 1 / 0
@Quiet("DIVISION_BY_ZERO") val aliased = 1 / 0
@Suppress("warnings") val everyWarning = 1 / 0

@Suppress("WARNINGS") val notEveryWarning = 1 / 0
//                                          ^^^^^ K32001 beside-suppression-annotation
@my.Suppress("DIVISION_BY_ZERO") val other = 1 / 0
//                                           ^^^^^ K32001 beside-suppression-annotation

class Adjacent {
    @Suppress(NAME) fun covered() = 1 / 0;fun next() = 1 / 0
//                                                     ^^^^^ K32001 beside-suppression-annotation

    fun local() {
        @Suppress(NAME) val covered = 1 / 0
        println(@Suppress(NAME) (covered / 0))
        println(covered / 0)
//              ^^^^^^^^^^^ K32001 beside-suppression-annotation
    }
}
