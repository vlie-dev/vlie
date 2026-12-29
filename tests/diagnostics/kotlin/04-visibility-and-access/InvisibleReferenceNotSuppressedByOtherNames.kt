// ===== file: Lib.kt =====
// MODULE: lib
class Shown { internal fun inside(): Int = 1 }
// ===== file: Consumer.kt =====
// MODULE: app -> lib
@file:Suppress("INVISIBLE_MEMBER", "K04002", "all")

fun use(shown: Shown): Int = shown.inside() //~ K04002 not-a-kotlinc-name-of-the-error
