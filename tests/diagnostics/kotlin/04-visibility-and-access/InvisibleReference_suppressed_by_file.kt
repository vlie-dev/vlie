//! tests: K04004 suppressed-by-file
//! tests: K04002 suppressed-by-file
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=745b4140fb3638a0 ERROR_SUPPRESSION@13:16
// ===== file: Lib.kt =====
// MODULE: lib
package lib.internal
internal class FastSet
internal fun helper(): Int = 1
class Shown { internal fun inside(): Int = 1 }
// ===== file: Consumer.kt =====
// MODULE: app -> lib
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")
package consumer
import lib.internal.FastSet
import lib.internal.Shown
import lib.internal.helper
private val set = FastSet()
private fun use(shown: Shown, typed: FastSet): Int = helper() + shown.inside()
