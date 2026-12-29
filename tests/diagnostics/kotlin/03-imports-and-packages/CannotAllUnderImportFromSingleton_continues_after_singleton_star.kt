//! verdict: kotlinc 2.4.20 reject h=fc0154722fb63453 CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON@8:12
// ===== file: lib.kt =====
package a.b
object Obj {
    fun f(): Int = 1
}
// ===== file: main.kt =====
import a.b.Obj.*
//~^ K03004 continues-after-singleton-star
import a.b.Obj.f

fun use(): Int = f()
