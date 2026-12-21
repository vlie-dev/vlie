// ===== file: lib.kt =====
package a.b
class C {
    fun member() {}
}
// ===== file: main.kt =====
import a.b.C.member
//~^ K03003
