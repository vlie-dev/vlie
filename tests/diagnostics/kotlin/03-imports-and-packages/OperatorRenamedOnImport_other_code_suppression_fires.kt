//! verdict: kotlinc 2.4.20 accept h=ad30cb043fd5e3bd OPERATOR_RENAMED_ON_IMPORT@9:16
// ===== file: lib.kt =====
package a.b
object Obj {
    operator fun Int.plus(other: String): Int = this
}
// ===== file: main.kt =====
@file:Suppress("UNUSED_VARIABLE")
import a.b.Obj.plus as minus
//~^ K03006 other-code-suppression-fires

fun use(): Int = 1.minus("a")
