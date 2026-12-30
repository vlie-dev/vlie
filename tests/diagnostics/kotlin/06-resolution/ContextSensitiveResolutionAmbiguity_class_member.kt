//! verdict: kotlinc 2.4.20 reject h=1411040f0eacfef4 CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY@10:9 INCOMPATIBLE_TYPES@10:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 class-member
enum class E { A }

class C {
    val A: Int = 1

    fun f(e: E): Int = when (e) {
        A -> 1
     // ^ K06016
        else -> 0
    }
}
