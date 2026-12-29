//! verdict: kotlinc 2.4.20 reject h=07ea5a97ca737a46 CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY@9:9 INCOMPATIBLE_TYPES@9:9
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 local-val
enum class E { A }

fun f(e: E): Int {
    val A = 5
    return when (e) {
        A -> 1
     // ^ K06016
        else -> 0
    }
}
