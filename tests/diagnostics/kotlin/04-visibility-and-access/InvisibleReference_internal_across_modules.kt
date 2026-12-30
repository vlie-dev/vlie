//! verdict: kotlinc 2.4.20 reject h=1544f36ae5ad60f6 INVISIBLE_REFERENCE@15:12 INVISIBLE_REFERENCE@18:5 INVISIBLE_REFERENCE@20:13 INVISIBLE_REFERENCE@22:13 INVISIBLE_REFERENCE@24:12 INVISIBLE_REFERENCE@26:11
//! tests: K04002 internal-across-modules
//! tests: K04004 internal-across-modules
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
