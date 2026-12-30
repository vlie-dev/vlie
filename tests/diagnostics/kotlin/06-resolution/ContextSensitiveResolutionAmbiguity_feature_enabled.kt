//! language-version: 2.4
//! tests: K06004 enabled-context-shorthand
//! verdict: kotlinc 2.5.0 accept h=34baefb1306d1c07
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 feature-enabled
//! expect: none
enum class Choice { A, B }

fun choose(choice: Choice): Int = when (choice) {
    A -> 1
    else -> 0
}
