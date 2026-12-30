//! verdict: kotlinc 2.4.20 accept h=0049125b8dbd034f
//! tests: K03003 object-member
//! expect: none
// ===== file: lib.kt =====
package a.b
object Obj {
    fun f() {}
}
// ===== file: main.kt =====
import a.b.Obj.f

fun g() = f()
