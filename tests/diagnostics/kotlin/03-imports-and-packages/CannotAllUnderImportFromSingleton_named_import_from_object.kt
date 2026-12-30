//! verdict: kotlinc 2.4.20 accept h=7e70d5c2f9c93658
//! tests: K03004 named-import-from-object
//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    fun f(): Int = 1
}
// ===== file: main.kt =====
import a.b.Obj.f

fun use(): Int = f()
