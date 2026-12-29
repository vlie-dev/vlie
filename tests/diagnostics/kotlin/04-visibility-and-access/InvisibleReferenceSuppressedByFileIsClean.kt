//! expect: none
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
