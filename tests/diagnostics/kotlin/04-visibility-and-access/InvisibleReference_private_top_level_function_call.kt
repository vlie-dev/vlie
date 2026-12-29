//! verdict: kotlinc 2.4.20 reject h=c400c1223fd9c3f8 INVISIBLE_REFERENCE@12:5 INVISIBLE_REFERENCE@14:9
// ===== file: a/One.kt =====
package a

private fun secret() = 1

private val hidden = 2
// ===== file: a/Same.kt =====
package a

fun peek(): Int =
    secret() +
//  ^ K04002 private-top-level-function-call
        hidden
//      ^ K04002 private-top-level-property-read
