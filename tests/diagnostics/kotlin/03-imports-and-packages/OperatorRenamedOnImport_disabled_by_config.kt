//! verdict: kotlinc 2.4.20 accept h=49243e9aeef85765 OPERATOR_RENAMED_ON_IMPORT@11:16
//! disable: K03006
//! tests: K03006 disabled-by-config
//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    operator fun Int.plus(other: String): Int = this
}
// ===== file: main.kt =====
import a.b.Obj.plus as minus

fun use(): Int = 1.minus("a")
