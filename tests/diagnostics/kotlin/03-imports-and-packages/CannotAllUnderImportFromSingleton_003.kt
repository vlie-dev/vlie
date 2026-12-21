// ===== file: lib.kt =====
package x
object Registry {
    fun add() {}
}
// ===== file: main.kt =====
import x.Registry.*
//~^ K03004
