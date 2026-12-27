//! expect: none
// ===== file: Hierarchy.kt =====
sealed interface Root {
    sealed interface Middle : Root {
        object Leaf : Middle
        object Terminal : Middle
        object TODO : Middle
    }
}

// ===== file: Use.kt =====
fun Leaf(): Int = 0

fun choose(root: Root): Int = when (root) {
    Leaf -> 1
    TODO -> 2
    else -> 0
}

class Consumer {
    fun Terminal(): Int = 0

    fun choose(root: Root): Int = when (root) {
        Terminal -> 1
        else -> 0
    }
}
