// ===== file: a/One.kt =====
package a

private fun secret() = 1

private val hidden = 2

fun open() = 3
// ===== file: b/Two.kt =====
package b

import a.secret
//~^ K04002 private-top-level-import
import a.hidden
//~^ K04002 private-top-level-import
import a.open

fun use(): Int =
    secret() +
//  ^ K04002 private-top-level-function-call
        hidden +
//      ^ K04002 private-top-level-property-read
        open()
