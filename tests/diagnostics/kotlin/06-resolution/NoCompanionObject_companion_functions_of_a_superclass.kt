//! tests: K06009 companion-functions-of-a-superclass
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9cb0b926a9789403
// ===== file: Lib.kt =====
package a.b
open class A { companion object { fun g(s: String) {} } }
class B : A() {
    companion object { fun g(i: Int) {} }
    fun use() { g("c"); g(1) }
}
class K { companion object { fun make() = 1 } }
typealias Alias = K
// ===== file: Use.kt =====
val made: Int = a.b.Alias.make()
