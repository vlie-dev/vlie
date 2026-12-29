//! verdict: kotlinc 2.4.20 accept h=10aac361ea6c6259
//! tests: K03006 operator-aliased-to-non-operator
//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    operator fun Int.plus(other: String): Int = this
}
// ===== file: main.kt =====
import a.b.Obj.plus as add

fun use(): Int = 1.add("a")
