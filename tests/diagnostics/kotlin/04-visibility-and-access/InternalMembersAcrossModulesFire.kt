// ===== file: Lib.kt =====
// MODULE: lib
package lib
class Made internal constructor(val a: Int) { constructor(s: String) : this(1) }
open class Base internal constructor(val a: Int)
class Shown {
    var size: Int = 1
        internal set
    internal class Inner
    internal object Single { val v = 1 }
    companion object {
        internal const val LIMIT = 1
        internal fun make() = 1
    }
}
var top: Int = 1
    internal set
internal typealias Hidden = String
typealias Open = String
internal object Alone { fun f() = 1 }
class Named { internal companion object { val z = 1 } }
// ===== file: App.kt =====
// MODULE: app -> lib
package app
import lib.*
fun use(p: Shown) {
    Made(1)
 // ^^^^ K04002
    Made("")
    p.size = 2
   // ^^^^ K04003
    p.size += 1
   // ^^^^ K04003
    p.size++
   // ^^^^ K04003
    println(p.size)
    top = 3
 // ^^^ K04003
    println(Shown.LIMIT)
               // ^^^^^ K04002
    println(Shown.make())
               // ^^^^ K04002
    val a = Shown.Inner()
               // ^^^^^ K04004
    println(Shown.Single.v)
               // ^^^^^^ K04004
    val b: Shown.Inner? = null
              // ^^^^^ K04004
    val c: Hidden = ""
        // ^^^^^^ K04004
    val d: Open = ""
    println(Alone.f())
         // ^^^^^ K04004
    println(Named.z)
         // ^^^^^ K04004
    println(Named.Companion.z)
               // ^^^^^^^^^ K04004
    println(lib.Alone.f())
             // ^^^^^ K04004
    val e: lib.Hidden = ""
            // ^^^^^^ K04004
}
class Sub : Base(1)
         // ^^^^ K04002
val o = object : Base(1) {}
              // ^^^^ K04002
