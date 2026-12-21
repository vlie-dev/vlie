//! expect: none
sealed class S {
    object Leaf : S()
}

class C {
    val Leaf: Int = 1

    fun f(s: S): Int = when (s) {
        S.Leaf -> 1
        else -> 0
    }
}
