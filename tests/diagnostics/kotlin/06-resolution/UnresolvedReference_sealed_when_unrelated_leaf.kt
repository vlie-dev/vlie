//! verdict: kotlinc 2.4.20 reject h=7a57e965df75c1ac UNRESOLVED_REFERENCE@22:5 UNRESOLVED_REFERENCE@24:5
//! options: -Xcontext-sensitive-resolution
//! tests: K06004 sealed-when-unrelated-leaf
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
