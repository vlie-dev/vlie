//! tests: K06004 member-function-does-not-hide-property
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9d2e131016ef06ba
// ===== file: Limits.kt =====
package p

val limits: List<Int> = listOf(2)

// ===== file: Main.kt =====
package p

val filters: List<Int> = listOf(1)

open class Base {
    fun limits() {}
}

class T : Base() {
    fun filters() {}

    fun sameFile() = filters.all { it > 0 }

    fun otherFile() = limits.all { it > 0 }
}
