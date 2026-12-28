//! expect: none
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
