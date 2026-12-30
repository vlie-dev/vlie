//! verdict: kotlinc 2.5.0 accept h=e2bc99d8ed508111
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 compatible-ordinary-value
//! expect: none
enum class Choice { A, B }

fun choose(choice: Choice): Int {
    val A = Choice.B
    return when (choice) {
        A -> 1
        Choice.B -> 2
        else -> 0
    }
}
