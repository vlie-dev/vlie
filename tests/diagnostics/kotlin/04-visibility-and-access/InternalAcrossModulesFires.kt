// ===== file: Lib.kt =====
// MODULE: lib
package lib
internal fun helper(): Int = 1
internal val setting: Int = 1
internal class Hidden
class Shown { internal fun inside(): Int = 1 }
// ===== file: App.kt =====
// MODULE: app -> lib
package app
import lib.*
import lib.helper
//~^ K04002
fun use(shown: Shown) {
    helper()
 // ^^^^^^ K04002
    val a = setting
         // ^^^^^^^ K04002
    val b = Hidden()
         // ^^^^^^ K04004
    val c: Hidden? = null
        // ^^^^^^ K04004
    shown.inside()
       // ^^^^^^ K04002
}
