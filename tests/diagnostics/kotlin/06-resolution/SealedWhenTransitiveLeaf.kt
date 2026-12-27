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
