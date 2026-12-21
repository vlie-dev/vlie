//! expect: none
sealed class S

object Leaf : S()

object Other : S()

fun f(s: S): Int = when (s) {
    Leaf -> 1
    Other -> 2
}
