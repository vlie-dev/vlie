// ===== file: lib.kt =====
package x
object Ops {
    fun times() {}
}
// ===== file: main.kt =====
import x.Ops.times as div
//~^ K03006
