//! verdict: kotlinc 2.4.20 accept h=968ad585be93b30a
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-object
//! expect: none
sealed class S

object Leaf : S()

object Other : S()

fun f(s: S): Int = when (s) {
    Leaf -> 1
    Other -> 2
}
