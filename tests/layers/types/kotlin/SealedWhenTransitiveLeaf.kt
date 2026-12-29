//! options: -Xcontext-sensitive-resolution
// ===== file: Hierarchy.kt =====
sealed class Base {
    sealed class Middle : Base() {
        object Leaf : Middle()
    }
}
// ===== file: Use.kt =====
fun Leaf(): Int = 0

fun choose(base: Base): Int = when (base) {
    Leaf -> 1
    else -> 0
}
