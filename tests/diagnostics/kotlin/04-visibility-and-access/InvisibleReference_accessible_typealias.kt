//! verdict: kotlinc 2.5.0 accept h=cd1a99d00d396dc2
//! tests: K04004 accessible-typealias
//! expect: none
// ===== file: Lib.kt =====
package lib
class Shown { companion object { val v = 1 } }
typealias Open = Shown
// ===== file: App.kt =====
package app
import lib.Open
class Close
private typealias Near = Close
interface Taker<X>
open class Base { protected typealias Kept = Close }
class Owner(val first: Owner.Mine?) : Taker<Owner.Mine> {
    private typealias Mine = Close
    val a: Mine? = null
    val b: Owner.Mine? = null
    class Nested { val c: Mine? = null }
    fun make(): Any = Mine()
}
class Sub : Base() { val d: Kept? = null; val e: Base.Kept? = null }
val f: Close = Near()
val g = Near::class
val h: Open = Open()
val i = Open.v
