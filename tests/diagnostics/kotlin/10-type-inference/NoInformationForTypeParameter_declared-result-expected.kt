//! tests: K10003 declared-result-expected
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d07cdd77ea7ca035 USELESS_ELVIS_LEFT_IS_NULL@14:27
// The declared result of a function or getter is the expected type of its
// expression body and of what it returns.
interface R { fun m(): Int }
typealias L = R.(Int) -> Int
class C(val b: Boolean) {
    val x: L get() = if (b) { { p -> m() + p } } else { p -> m() }
    val y: L get() = when { b -> { p -> m() + p } else -> { p -> 1 } }
    val z: (R.() -> Int)? get() = if (b) { { m() } } else null
    fun f(): R.() -> Int = if (b) { { m() } } else { { 2 } }
    fun g(): (Int) -> Int { return if (b) { { it } } else { { it + 1 } } }
    val e: (Int) -> Int = null ?: { it + 1 }
    fun h(k: ((Int) -> Int)?): (Int) -> Int = k ?: { it + 1 }
}
