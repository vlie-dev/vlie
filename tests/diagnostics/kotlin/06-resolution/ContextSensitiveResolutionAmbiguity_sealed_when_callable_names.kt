//! verdict: kotlinc 2.4.20 reject h=5521fd9bf48c13de FUNCTION_CALL_EXPECTED@18:5 INCOMPATIBLE_TYPES@18:5 FUNCTION_CALL_EXPECTED@19:5 FUNCTION_CALL_EXPECTED@27:9 INCOMPATIBLE_TYPES@27:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-when-callable-names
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
