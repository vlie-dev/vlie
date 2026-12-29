//! language-version: 2.4
//! verdict: kotlinc 2.4.20 reject h=caab7c11d5c3b1b2 UNRESOLVED_REFERENCE@8:5
//! tests: K06016 feature-disabled
//! tests: K06004 disabled-context-shorthand
enum class Choice { A, B }

fun choose(choice: Choice): Int = when (choice) {
    A -> 1 //~ K06004
    else -> 0
}
