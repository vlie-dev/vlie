//! verdict: kotlinc 2.4.20 accept h=f478e086d467fbaf REDUNDANT_ELSE_IN_WHEN@14:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-qualified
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
