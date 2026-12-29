//! verdict: kotlinc 2.4.20 reject h=0906e8c1c387b1eb CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON@8:12
// ===== file: lib.kt =====
package a.b
object Obj {
    fun f() {}
}
// ===== file: main.kt =====
import a.b.Obj.*
//~^ K03004 star-import-from-object
