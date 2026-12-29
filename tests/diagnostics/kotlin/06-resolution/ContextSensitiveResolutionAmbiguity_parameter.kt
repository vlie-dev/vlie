//! verdict: kotlinc 2.4.20 reject h=df98c3fd9f395ae6 CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY@7:5 INCOMPATIBLE_TYPES@7:5
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 parameter
enum class E { A }

fun f(e: E, A: Int): Int = when (e) {
    A -> 1
 // ^ K06016
    else -> 0
}
