//! verdict: kotlinc 2.4.20 reject h=ab69edf407c3f619 INCOMPATIBLE_TYPES@28:5 UNRESOLVED_REFERENCE@34:5
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-when-transitive-ambiguity
// ===== file: Hierarchy.kt =====
sealed interface Root {
    sealed interface Middle : Root {
        object Leaf : Middle
    }
}

sealed interface Duplicate {
    sealed interface Left : Duplicate {
        object Shared : Left
    }
    sealed interface Right : Duplicate {
        object Shared : Right
    }
}

object External {
    object Leaf
}

// ===== file: Use.kt =====
import External.Leaf

fun choose(root: Root, Leaf: Int): Int = when (root) {
    Leaf -> 1
    //~^ K06016
    else -> 0
}

fun chooseDuplicate(root: Duplicate): Int = when (root) {
    Shared -> 1
    //~^ K06016
    else -> 0
}

fun chooseImported(root: Root): Int = when (root) {
    Leaf -> 1
    //~^ K06016
    else -> 0
}
