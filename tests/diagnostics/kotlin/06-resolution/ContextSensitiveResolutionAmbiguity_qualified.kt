//! verdict: kotlinc 2.4.20 accept h=5b4be10a72a9ad0e REDUNDANT_ELSE_IN_WHEN@12:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 qualified
//! expect: none
enum class E { A }

class C {
    val A: Int = 1

    fun f(e: E): Int = when (e) {
        E.A -> 1
        else -> 0
    }
}
