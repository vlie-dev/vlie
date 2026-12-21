// ===== file: lib.kt =====
package p
object Config {
    val n: Int = 1
}
// ===== file: main.kt =====
import p.Config.*
//~^ K03004
