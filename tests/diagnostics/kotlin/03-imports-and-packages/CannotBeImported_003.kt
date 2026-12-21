// ===== file: lib.kt =====
package m
class Bar {
    fun baz() {}
}
// ===== file: main.kt =====
import m.Bar.baz
//~^ K03003
