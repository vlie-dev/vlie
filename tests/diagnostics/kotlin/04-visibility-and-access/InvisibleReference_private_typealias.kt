//! verdict: kotlinc 2.5.0 reject h=7898162a1aa5e62b INVISIBLE_REFERENCE@20:8 INVISIBLE_REFERENCE@22:12 INVISIBLE_REFERENCE@24:13 INVISIBLE_REFERENCE@26:8 INVISIBLE_REFERENCE@28:8 INVISIBLE_REFERENCE@30:9 INVISIBLE_REFERENCE@32:13 INVISIBLE_REFERENCE@34:9 INVISIBLE_REFERENCE@36:13 INVISIBLE_REFERENCE@38:9 INVISIBLE_REFERENCE@40:22 INVISIBLE_REFERENCE@42:9 INVISIBLE_REFERENCE@44:9 INVISIBLE_REFERENCE@46:13 INVISIBLE_REFERENCE@48:2 INVISIBLE_REFERENCE@50:34 INVISIBLE_REFERENCE@53:13 INVISIBLE_REFERENCE@55:12
//! tests: K04004 private-typealias
//! tests: K04004 suppressed-in-declaration
// ===== file: Lib.kt =====
package lib
class Shown(val n: Int = 1) { companion object { val v = 1 } }
open class Base
object Single { val k = 1 }
annotation class Mark
private typealias Hidden = Shown
private typealias HiddenBase = Base
private typealias HiddenSingle = Single
private typealias HiddenMark = Mark
private typealias Action = () -> Unit
private typealias Many<X> = List<X>
// ===== file: App.kt =====
package app
import lib.*
import lib.Hidden
val a: Hidden? = null
    // ^^^^^^ K04004
val b: lib.Hidden? = null
        // ^^^^^^ K04004
val c: List<Hidden>? = null
         // ^^^^^^ K04004
val d: Action? = null
    // ^^^^^^ K04004
val e: Many<Int>? = null
    // ^^^^ K04004
val f = Hidden()
     // ^^^^^^ K04004
val g = lib.Hidden()
         // ^^^^^^ K04004
val h = Hidden.v
     // ^^^^^^ K04004
val i = lib.Hidden.v
         // ^^^^^^ K04004
val j = Hidden::class
     // ^^^^^^ K04004
val k: () -> Any = ::Hidden
                  // ^^^^^^ K04004
val l = HiddenSingle
     // ^^^^^^^^^^^^ K04004
val m = HiddenSingle.k
     // ^^^^^^^^^^^^ K04004
class Sub : HiddenBase()
         // ^^^^^^^^^^ K04004
@HiddenMark fun marked() {}
//~^ K04004
fun test(x: Any): Boolean = x is Hidden
                              // ^^^^^^ K04004
fun local() {
    val x = Hidden(2)
         // ^^^^^^ K04004
    val y: Hidden = x
        // ^^^^^^ K04004
    println(y.n)
}
@Suppress("INVISIBLE_REFERENCE")
fun quiet(x: Hidden): Any = Hidden(x.n)
