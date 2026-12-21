// ===== file: lib.kt =====
package a.b
object Obj {
    fun plus() {}
}
// ===== file: main.kt =====
import a.b.Obj.plus as minus
//~^ K03006
