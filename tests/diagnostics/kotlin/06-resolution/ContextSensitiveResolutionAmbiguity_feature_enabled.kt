//! language-version: 2.4
//! tests: K06004 enabled-context-shorthand
//! verdict: kotlinc 2.4.20 accept h=f63a9bcd9d9ce4bc
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 feature-enabled
//! expect: none
enum class Choice { A, B }

fun choose(choice: Choice): Int = when (choice) {
    A -> 1
    else -> 0
}
