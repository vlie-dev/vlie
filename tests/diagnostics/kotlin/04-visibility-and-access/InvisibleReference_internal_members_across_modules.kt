//! verdict: kotlinc 2.4.20 reject h=dae64c4fd9b952e2 INVISIBLE_REFERENCE@31:5 INVISIBLE_SETTER@34:7 INVISIBLE_SETTER@36:7 INVISIBLE_SETTER@38:7 INVISIBLE_SETTER@41:5 INVISIBLE_REFERENCE@43:19 INVISIBLE_REFERENCE@45:19 INVISIBLE_REFERENCE@47:19 INVISIBLE_REFERENCE@49:19 INVISIBLE_REFERENCE@49:26 INVISIBLE_REFERENCE@51:18 INVISIBLE_REFERENCE@53:12 INVISIBLE_REFERENCE@56:13 INVISIBLE_REFERENCE@56:19 INVISIBLE_REFERENCE@58:19 INVISIBLE_REFERENCE@60:19 INVISIBLE_REFERENCE@60:29 INVISIBLE_REFERENCE@62:17 INVISIBLE_REFERENCE@62:23 INVISIBLE_REFERENCE@64:16 INVISIBLE_REFERENCE@67:13 INVISIBLE_REFERENCE@69:18
//! tests: K04002 internal-members-across-modules
//! tests: K04003 internal-members-across-modules
//! tests: K04004 internal-members-across-modules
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
