//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    fun f() {}
}
// ===== file: main.kt =====
import a.b.Obj.f

fun g() = f()
