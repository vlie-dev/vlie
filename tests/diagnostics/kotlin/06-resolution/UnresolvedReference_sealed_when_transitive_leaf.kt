//! verdict: kotlinc 2.4.20 reject h=73d3dc6063d46f8b UNRESOLVED_REFERENCE@21:5 UNRESOLVED_REFERENCE@26:5
//! options: -Xcontext-sensitive-resolution
//! tests: K06004 sealed-when-transitive-leaf
//! expect: none
// ===== file: Hierarchy.kt =====
sealed interface Root {
    sealed interface Sibling : Root
    sealed interface Middle : Root {
        object Leaf : Middle, Sibling
    }
}

sealed class Base {
    sealed class Step : Base() {
        object Terminal : Step()
    }
}

// ===== file: Use.kt =====
fun choose(root: Root): Int = when (root) {
    Leaf -> 1
    else -> 0
}

fun chooseClass(base: Base): Int = when (base) {
    Terminal -> 1
    else -> 0
}
// ===== after edit: Hierarchy.kt =====
sealed interface Root {
    sealed interface Sibling : Root
    sealed interface Middle : Root {
        object Renamed : Middle, Sibling
    }
}

sealed class Base {
    sealed class Step : Base() {
        object Terminal : Step()
    }
}
