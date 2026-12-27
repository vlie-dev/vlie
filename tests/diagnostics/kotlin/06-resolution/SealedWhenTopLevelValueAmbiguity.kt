// ===== file: Hierarchy.kt =====
sealed interface Root {
    sealed interface Middle : Root {
        object Leaf : Middle
    }
}

// ===== file: Use.kt =====
val Leaf: Int = 0

fun choose(root: Root): Int = when (root) {
    Leaf -> 1
    //~^ K06016
    else -> 0
}

class Consumer {
    fun Leaf(): Int = 0

    fun choose(root: Root): Int = when (root) {
        Leaf -> 1
        //~^ K06016
        else -> 0
    }
}
