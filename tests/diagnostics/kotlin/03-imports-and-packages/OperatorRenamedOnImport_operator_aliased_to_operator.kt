//! verdict: kotlinc 2.4.20 accept h=e0a9671c8f300feb OPERATOR_RENAMED_ON_IMPORT@8:16
// ===== file: lib.kt =====
package a.b
object Obj {
    operator fun Int.plus(other: String): Int = this
}
// ===== file: main.kt =====
import a.b.Obj.plus as minus
//~^ K03006 operator-aliased-to-operator
