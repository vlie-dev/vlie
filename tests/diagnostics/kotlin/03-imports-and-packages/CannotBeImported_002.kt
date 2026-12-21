// ===== file: lib.kt =====
package x
class Foo {
    val prop: Int = 1
}
// ===== file: main.kt =====
import x.Foo.prop
//~^ K03003
