sealed class S

object Leaf : S()

class C {
    val Leaf: Int = 1

    fun f(s: S): Int = when (s) {
        Leaf -> 1
     // ^^^^ K06016
        else -> 0
    }
}
