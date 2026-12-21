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
