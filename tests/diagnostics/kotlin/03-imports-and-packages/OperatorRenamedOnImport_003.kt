// ===== file: lib.kt =====
package m
object N {
    fun get() {}
}
// ===== file: main.kt =====
import m.N.get as set
//~^ K03006
