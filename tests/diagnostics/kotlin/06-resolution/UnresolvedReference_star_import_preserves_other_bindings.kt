//! tests: K06004 star-import-preserves-other-bindings
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ce7599631abf06a9
// ===== file: a.kt =====
// A star import of a class imports its nested classes, never its instance
// members.
package lib
class C { fun inst(): Int = 1; val prop = 2; class N; companion object { fun comp() = 3 } }
fun println(x: Int, y: Int): Int = x
fun only(x: Int): Int = x
// ===== file: b.kt =====
package user
import lib.*
import lib.C.*
fun inst(): String = "top"
fun use() {
    val s: String = inst()
    val n = N()
    val r: Int = println(1, 2)
    println("x")
    val o: Int = only(1)
}
