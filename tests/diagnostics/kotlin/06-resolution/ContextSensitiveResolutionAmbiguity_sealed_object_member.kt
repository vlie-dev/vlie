//! verdict: kotlinc 2.4.20 reject h=3f42812db01c7382 INCOMPATIBLE_TYPES@12:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-object-member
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
