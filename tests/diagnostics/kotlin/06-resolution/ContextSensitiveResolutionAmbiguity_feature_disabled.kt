//! language-version: 2.4
//! verdict: kotlinc 2.5.0 reject h=4351815fe034d959 UNRESOLVED_REFERENCE@8:5
//! tests: K06016 feature-disabled
//! tests: K06004 disabled-context-shorthand
enum class Choice { A, B }

fun choose(choice: Choice): Int = when (choice) {
    A -> 1 //~ K06004
    else -> 0
}
