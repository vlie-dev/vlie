//! verdict: kotlinc 2.4.20 accept h=a30c7f76b17b31d8
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 sealed-class-leaf
//! expect: none
sealed class S

class Branch(val x: Int) : S()

class C {
    val Branch: S = Branch(1)

    fun f(s: S): Int = when (s) {
        Branch -> 1
        else -> 0
    }
}
