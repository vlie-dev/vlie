//! verdict: kotlinc 2.4.20 reject h=c82d740e63e55183 INCOMPATIBLE_TYPES@15:5 INCOMPATIBLE_TYPES@24:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-when-top-level-value-ambiguity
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
