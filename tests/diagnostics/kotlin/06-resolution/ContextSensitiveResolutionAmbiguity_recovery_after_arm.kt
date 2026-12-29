//! verdict: kotlinc 2.4.20 reject h=ff20cc8c193e544a CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY@9:9
//! tests: K06016 nullable-ordinary-value
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 recovery-after-arm
enum class Choice { A, B }

fun choose(choice: Choice, A: Choice?): Int {
    return when (choice) {
        A -> 1 //~ K06016
        Choice.B -> 2
        else -> 0
    }
}
