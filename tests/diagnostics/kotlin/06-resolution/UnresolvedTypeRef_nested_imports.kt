//! tests: K06001 nested-imports
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=eb7fd1fb0872e0d9
// ===== file: a.kt =====
// An import may name a typealias, a nested class, a member of an object or
// companion object, or an enum entry.
package lib
typealias StrMap<V> = Map<String, V>
typealias Name = String
class Outer {
    class Nested { val n = 1 }
    companion object { const val K = 5; fun make(): Outer = Outer() }
    enum class E { A, B }
}
object Obj { val v = 1; fun f(): Int = 2 }
enum class Color { RED, GREEN }
// ===== file: b.kt =====
package user
import lib.StrMap
import lib.Name
import lib.Outer.Nested
import lib.Outer.Companion.make
import lib.Outer.Companion.K
import lib.Outer.E.A
import lib.Obj.f
import lib.Obj.v
import lib.Color.*
import lib.StrMap as SM
fun use(m: StrMap<Int>, q: SM<String>): Name {
    val n: Int = Nested().n
    val o = make()
    val k: Int = K
    val a = A
    val x: Int = f() + v
    val c = RED
    return "s"
}
