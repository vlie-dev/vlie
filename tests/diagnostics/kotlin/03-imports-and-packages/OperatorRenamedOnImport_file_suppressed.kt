//! verdict: kotlinc 2.4.20 accept h=5fb90b1bb54d67b7
//! tests: K03006 file-suppressed
//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    operator fun Int.plus(other: String): Int = this
}
// ===== file: main.kt =====
@file:Suppress("OPERATOR_RENAMED_ON_IMPORT")
import a.b.Obj.plus as minus

fun use(): Int = 1.minus("a")
