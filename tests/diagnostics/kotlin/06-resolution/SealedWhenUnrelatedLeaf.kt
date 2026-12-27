// ===== file: Hierarchy.kt =====
sealed interface Root {
    sealed interface Middle : Root {
        object Leaf : Middle
    }
}

object Unrelated {
    object Other
}

open class OpenBranch : Root
object Holder {
    object Indirect : OpenBranch()
}

// ===== file: Use.kt =====
fun choose(root: Root): Int = when (root) {
    Other -> 1
    //~^ K06004
    Indirect -> 2
    //~^ K06004
    else -> 0
}
